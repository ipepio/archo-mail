//! Inicio de sesión OAuth2 en el navegador del sistema (RFC 8252 + PKCE) y renovación.
//! No abre el navegador ni guarda nada: devuelve la URL y entrega el resultado a quien llama.
use super::Result;
use base64::Engine as _;
use sha2::Digest as _;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant, SystemTime};
use url::{form_urlencoded, Url};

/// La sesión fue revocada o caducó: solo se arregla volviendo a entrar en el navegador.
pub const SIGN_IN_AGAIN: &str = "La sesión ha caducado. Vuelve a iniciar sesión.";

const LISTEN_FAILED: &str = "No se pudo abrir el puerto local para recibir el inicio de sesión.";
const START_FAILED: &str = "No se pudo preparar el inicio de sesión.";
const RANDOM_FAILED: &str = "No se pudo generar el código de seguridad del inicio de sesión.";
const CANCELLED: &str = "Se ha cancelado el inicio de sesión.";
const TIMED_OUT: &str = "El inicio de sesión ha tardado demasiado. Inténtalo de nuevo.";
const DENIED: &str = "Has cancelado el acceso en el navegador.";
const AUTH_ERROR: &str = "El proveedor no completó el inicio de sesión. Inténtalo de nuevo.";
const INVALID_CLIENT: &str =
    "El registro de la aplicación no es válido. Comprueba el identificador y el secreto del cliente.";
const NETWORK: &str =
    "No se pudo contactar con el proveedor de correo. Revisa la conexión a la red.";
const REJECTED: &str = "El proveedor de correo rechazó el acceso. Inténtalo de nuevo.";
const UNAVAILABLE: &str =
    "El proveedor de correo no está disponible ahora mismo. Inténtalo de nuevo más tarde.";
const REDIRECTED: &str =
    "El proveedor de correo redirigió la petición a otra dirección. No se puede completar el inicio de sesión.";
const BAD_RESPONSE: &str = "La respuesta del proveedor de correo no es válida.";
const LONG_RESPONSE: &str = "La respuesta del proveedor de correo es demasiado larga.";
const BAD_EXPIRES: &str = "El proveedor devolvió una duración de acceso no válida.";
const BAD_TOKEN: &str = "El proveedor devolvió un acceso no válido.";
const BAD_TOKEN_TYPE: &str = "El proveedor no devolvió un acceso de tipo Bearer.";
const NO_REFRESH: &str = "El proveedor no permitió mantener la sesión. Vuelve a intentarlo.";
const MISSING_SCOPE: &str =
    "Falta el permiso de correo. Marca la casilla de acceso a tu correo al iniciar sesión.";
const NO_EMAIL: &str =
    "No se pudo obtener una dirección de correo válida. Escribe tu dirección o elige otra cuenta.";

// Sin `openid email`: con ellos Google añade una pantalla de «Iniciar sesión» antes de la del
// permiso, y parece que se entra dos veces. La dirección la da el perfil de Gmail.
const GOOGLE_SCOPE: &str = GOOGLE_MAIL_SCOPE;
const MICROSOFT_SCOPE: &str = "openid email offline_access https://outlook.office.com/IMAP.AccessAsUser.All https://outlook.office.com/SMTP.Send";
const GOOGLE_MAIL_SCOPE: &str = "https://mail.google.com/";
const MICROSOFT_IMAP_SCOPE: &str = "https://outlook.office.com/IMAP.AccessAsUser.All";

const TIMEOUT: Duration = Duration::from_secs(15);
const READ_TIMEOUT: Duration = Duration::from_secs(2);
const DRAIN: Duration = Duration::from_millis(500);
const WAIT_TOTAL: Duration = Duration::from_secs(300);
const POLL_INTERVAL: Duration = Duration::from_millis(100);
const MAX_REQUEST_BYTES: usize = 8 * 1024;
const MAX_RESPONSE_BYTES: usize = 64 * 1024;
const MAX_TOKEN_BYTES: usize = 16 * 1024;
const MIN_EXPIRES: u64 = 60;
const MAX_EXPIRES: u64 = 24 * 60 * 60;
const DEFAULT_EXPIRES: u64 = 3600;

const SUCCESS_PAGE: &str = "<!doctype html><html lang=\"es\"><head><meta charset=\"utf-8\"><title>Correo de Archo</title></head><body><p>Ya puedes volver a Correo.</p></body></html>";
const ERROR_PAGE: &str = "<!doctype html><html lang=\"es\"><head><meta charset=\"utf-8\"><title>Correo de Archo</title></head><body><p>No se ha iniciado sesión. Vuelve a Correo.</p></body></html>";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Service {
    Google,
    Microsoft,
}

/// Registro público de la aplicación. En escritorio `secret` no es confidencial.
#[derive(Clone)]
pub struct Client {
    pub id: String,
    pub secret: Option<String>,
}

/// Resultado de un acceso o de una renovación. No implementa `Debug`: contiene secretos.
#[derive(Clone)]
pub struct Grant {
    pub email: String,
    pub access: String,
    pub refresh: String,
    pub expires: SystemTime,
}

#[derive(Clone)]
struct Endpoints {
    authorize: String,
    token: String,
    /// Dirección de la cuenta cuando el acceso no trae `id_token`.
    profile: Option<String>,
}

impl Service {
    fn endpoints(self) -> Endpoints {
        match self {
            Service::Google => Endpoints {
                authorize: "https://accounts.google.com/o/oauth2/v2/auth".into(),
                token: "https://oauth2.googleapis.com/token".into(),
                profile: Some("https://gmail.googleapis.com/gmail/v1/users/me/profile".into()),
            },
            Service::Microsoft => Endpoints {
                authorize: "https://login.microsoftonline.com/common/oauth2/v2.0/authorize".into(),
                token: "https://login.microsoftonline.com/common/oauth2/v2.0/token".into(),
                profile: None,
            },
        }
    }

    fn scope(self) -> &'static str {
        match self {
            Service::Google => GOOGLE_SCOPE,
            Service::Microsoft => MICROSOFT_SCOPE,
        }
    }

    fn redirect_host(self) -> &'static str {
        match self {
            Service::Google => "127.0.0.1",
            Service::Microsoft => "localhost",
        }
    }
}

pub struct Flow {
    listener: TcpListener,
    url: String,
    state: String,
    verifier: String,
    redirect_uri: String,
    service: Service,
    client: Client,
    written: String,
    endpoints: Endpoints,
}

enum Outcome {
    Ignore,
    Failed(&'static str),
    Code(String),
}

impl Flow {
    /// Abre un puerto efímero en el bucle local y prepara la URL de autorización.
    pub fn start(service: Service, client: &Client, email: &str) -> Result<Self> {
        Self::start_with(service, client.clone(), email, service.endpoints())
    }

    fn start_with(
        service: Service,
        client: Client,
        email: &str,
        endpoints: Endpoints,
    ) -> Result<Self> {
        let listener = TcpListener::bind(("127.0.0.1", 0)).map_err(|_| LISTEN_FAILED)?;
        let port = listener.local_addr().map_err(|_| LISTEN_FAILED)?.port();
        let redirect_uri = format!("http://{}:{port}/", service.redirect_host());
        let state = random_b64()?;
        let verifier = random_b64()?;
        let challenge = code_challenge(&verifier);
        let mut url = Url::parse(&endpoints.authorize).map_err(|_| START_FAILED)?;
        {
            let mut query = url.query_pairs_mut();
            query.append_pair("response_type", "code");
            query.append_pair("client_id", &client.id);
            query.append_pair("redirect_uri", &redirect_uri);
            query.append_pair("scope", service.scope());
            query.append_pair("state", &state);
            query.append_pair("code_challenge", &challenge);
            query.append_pair("code_challenge_method", "S256");
            if !email.is_empty() {
                query.append_pair("login_hint", email);
            }
            if service == Service::Google {
                query.append_pair("access_type", "offline");
                query.append_pair("prompt", "consent");
            }
        }
        Ok(Self {
            listener,
            url: url.to_string(),
            state,
            verifier,
            redirect_uri,
            service,
            client,
            written: email.to_string(),
            endpoints,
        })
    }

    /// URL que debe abrirse en el navegador del sistema.
    pub fn url(&self) -> &str {
        &self.url
    }

    /// Espera la redirección (máximo 5 minutos o hasta `cancel`) y canjea el código.
    pub fn finish(self, cancel: &AtomicBool) -> Result<Grant> {
        let Flow {
            listener,
            state,
            verifier,
            redirect_uri,
            service,
            client,
            written,
            endpoints,
            ..
        } = self;
        listener.set_nonblocking(true).map_err(|_| LISTEN_FAILED)?;
        let deadline = Instant::now() + WAIT_TOTAL;
        let code = loop {
            if cancel.load(Ordering::Relaxed) {
                return Err(CANCELLED);
            }
            if Instant::now() >= deadline {
                return Err(TIMED_OUT);
            }
            match listener.accept() {
                Ok((stream, _)) => match handle_connection(stream, &state) {
                    Outcome::Ignore => continue,
                    Outcome::Failed(message) => return Err(message),
                    Outcome::Code(code) => break code,
                },
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                    thread::sleep(POLL_INTERVAL);
                }
                Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(_) => return Err(LISTEN_FAILED),
            }
        };
        drop(listener);
        let mut serializer = form_urlencoded::Serializer::new(String::new());
        serializer.append_pair("grant_type", "authorization_code");
        serializer.append_pair("code", &code);
        serializer.append_pair("redirect_uri", &redirect_uri);
        serializer.append_pair("client_id", &client.id);
        serializer.append_pair("code_verifier", &verifier);
        if let Some(secret) = &client.secret {
            serializer.append_pair("client_secret", secret);
        }
        let form = serializer.finish();
        let value = token_request(&endpoints.token, &form)?;
        let data = parse_token(&value, service, true)?;
        // La cuenta elegida en el navegador manda sobre la dirección escrita.
        let chosen = data.email.or_else(|| {
            let endpoint = endpoints.profile.as_deref()?;
            profile_email(endpoint, &data.access)
        });
        let email = match chosen {
            Some(email) => email,
            None => {
                super::address(&written).map_err(|_| NO_EMAIL)?;
                written
            }
        };
        let refresh = data.refresh.ok_or(NO_REFRESH)?;
        Ok(Grant {
            email,
            access: data.access,
            refresh,
            expires: SystemTime::now() + Duration::from_secs(data.expires_in),
        })
    }
}

/// Obtiene un token de acceso nuevo. Conserva `refresh` si el servidor no lo rota.
pub fn refresh(
    service: Service,
    client: &Client,
    email: &str,
    refresh_token: &str,
) -> Result<Grant> {
    refresh_at(service, client, email, refresh_token, &service.endpoints())
}

fn refresh_at(
    service: Service,
    client: &Client,
    email: &str,
    refresh_token: &str,
    endpoints: &Endpoints,
) -> Result<Grant> {
    let mut serializer = form_urlencoded::Serializer::new(String::new());
    serializer.append_pair("grant_type", "refresh_token");
    serializer.append_pair("refresh_token", refresh_token);
    serializer.append_pair("client_id", &client.id);
    if let Some(secret) = &client.secret {
        serializer.append_pair("client_secret", secret);
    }
    let form = serializer.finish();
    let value = token_request(&endpoints.token, &form)?;
    let data = parse_token(&value, service, false)?;
    let email = data.email.unwrap_or_else(|| email.to_string());
    let refresh = data.refresh.unwrap_or_else(|| refresh_token.to_string());
    Ok(Grant {
        email,
        access: data.access,
        refresh,
        expires: SystemTime::now() + Duration::from_secs(data.expires_in),
    })
}

fn random_b64() -> Result<String> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|_| RANDOM_FAILED)?;
    Ok(base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes))
}

fn code_challenge(verifier: &str) -> String {
    let digest = sha2::Sha256::digest(verifier.as_bytes());
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(digest)
}

fn read_request_line(stream: &mut TcpStream) -> Option<String> {
    // El límite es para la petición entera: una conexión que gotea bytes no retiene el flujo.
    let deadline = Instant::now() + READ_TIMEOUT;
    let mut buffer = Vec::new();
    let mut chunk = [0u8; 512];
    while buffer.len() < MAX_REQUEST_BYTES {
        let left = deadline.checked_duration_since(Instant::now())?;
        stream
            .set_read_timeout(Some(left.max(Duration::from_millis(1))))
            .ok()?;
        let want = (MAX_REQUEST_BYTES - buffer.len()).min(chunk.len());
        match stream.read(&mut chunk[..want]) {
            Ok(0) => return None,
            Ok(read) => {
                buffer.extend_from_slice(&chunk[..read]);
                if let Some(position) = buffer.iter().position(|&byte| byte == b'\n') {
                    let mut line = &buffer[..position];
                    if line.last() == Some(&b'\r') {
                        line = &line[..line.len() - 1];
                    }
                    return std::str::from_utf8(line).ok().map(str::to_string);
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => return None,
        }
    }
    None
}

fn handle_connection(stream: TcpStream, expected_state: &str) -> Outcome {
    let mut stream = stream;
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_write_timeout(Some(READ_TIMEOUT));
    let Some(line) = read_request_line(&mut stream) else {
        return Outcome::Ignore;
    };
    let mut parts = line.split_ascii_whitespace();
    let (Some(method), Some(target), Some(version)) = (parts.next(), parts.next(), parts.next())
    else {
        return Outcome::Ignore;
    };
    if parts.next().is_some() || !version.starts_with("HTTP/") {
        return Outcome::Ignore;
    }
    if method != "GET" {
        let _ = respond(&mut stream, 400, ERROR_PAGE);
        return Outcome::Ignore;
    }
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    if path != "/" {
        let _ = respond(&mut stream, 404, ERROR_PAGE);
        return Outcome::Ignore;
    }
    let mut state_param = None;
    let mut code = None;
    let mut error = None;
    for (key, value) in form_urlencoded::parse(query.as_bytes()) {
        match key.as_ref() {
            "state" if state_param.is_none() => state_param = Some(value.into_owned()),
            "code" if code.is_none() => code = Some(value.into_owned()),
            "error" if error.is_none() => error = Some(value.into_owned()),
            _ => {}
        }
    }
    let Some(state_param) = state_param else {
        let _ = respond(&mut stream, 400, ERROR_PAGE);
        return Outcome::Ignore;
    };
    if state_param != expected_state {
        let _ = respond(&mut stream, 400, ERROR_PAGE);
        return Outcome::Ignore;
    }
    if let Some(error) = error {
        let _ = respond(&mut stream, 400, ERROR_PAGE);
        return if error == "access_denied" {
            Outcome::Failed(DENIED)
        } else {
            Outcome::Failed(AUTH_ERROR)
        };
    }
    match code {
        Some(code) if !code.is_empty() => {
            let _ = respond(&mut stream, 200, SUCCESS_PAGE);
            Outcome::Code(code)
        }
        _ => {
            let _ = respond(&mut stream, 400, ERROR_PAGE);
            Outcome::Ignore
        }
    }
}

fn respond(stream: &mut TcpStream, status: u16, page: &str) -> std::io::Result<()> {
    let reason = match status {
        200 => "OK",
        400 => "Bad Request",
        404 => "Not Found",
        _ => "Error",
    };
    let head = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\nCache-Control: no-store\r\nReferrer-Policy: no-referrer\r\nContent-Security-Policy: default-src 'none'\r\nX-Content-Type-Options: nosniff\r\n\r\n",
        page.len()
    );
    stream.write_all(head.as_bytes())?;
    stream.write_all(page.as_bytes())?;
    stream.flush()?;
    // Cerrar con parte de la petición sin leer corta la conexión, y el navegador puede
    // enseñar un error en lugar de la página. Se vacía, con un límite.
    stream.shutdown(std::net::Shutdown::Write)?;
    let deadline = Instant::now() + DRAIN;
    let mut rest = [0u8; 1024];
    while let Some(left) = deadline.checked_duration_since(Instant::now()) {
        stream.set_read_timeout(Some(left.max(Duration::from_millis(1))))?;
        match stream.read(&mut rest) {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }
    }
    Ok(())
}

fn valid_token(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= MAX_TOKEN_BYTES
        && value.bytes().all(|byte| byte.is_ascii_graphic())
}

struct TokenData {
    access: String,
    refresh: Option<String>,
    expires_in: u64,
    email: Option<String>,
}

fn parse_token(
    value: &serde_json::Value,
    service: Service,
    require_refresh: bool,
) -> Result<TokenData> {
    let access = value
        .get("access_token")
        .and_then(|field| field.as_str())
        .ok_or(BAD_TOKEN)?;
    if !valid_token(access) {
        return Err(BAD_TOKEN);
    }
    let token_type = value
        .get("token_type")
        .and_then(|field| field.as_str())
        .ok_or(BAD_TOKEN_TYPE)?;
    if !token_type.eq_ignore_ascii_case("Bearer") {
        return Err(BAD_TOKEN_TYPE);
    }
    let expires_in = match value.get("expires_in") {
        None | Some(serde_json::Value::Null) => DEFAULT_EXPIRES,
        // Microsoft concede a veces más de un día: se recorta, no se rechaza.
        Some(field) => field
            .as_u64()
            .ok_or(BAD_EXPIRES)?
            .clamp(MIN_EXPIRES, MAX_EXPIRES),
    };
    let refresh = match value.get("refresh_token") {
        None | Some(serde_json::Value::Null) => None,
        Some(field) => {
            let raw = field.as_str().ok_or(BAD_TOKEN)?;
            if raw.is_empty() {
                None
            } else {
                if !valid_token(raw) {
                    return Err(BAD_TOKEN);
                }
                Some(raw.to_string())
            }
        }
    };
    if require_refresh && refresh.is_none() {
        return Err(NO_REFRESH);
    }
    check_scope(value, service)?;
    let email = id_token_email(value.get("id_token"), service);
    Ok(TokenData {
        access: access.to_string(),
        refresh,
        expires_in,
        email,
    })
}

fn check_scope(value: &serde_json::Value, service: Service) -> Result<()> {
    let Some(scope) = value.get("scope") else {
        return Ok(());
    };
    if scope.is_null() {
        return Ok(());
    }
    let scope = scope.as_str().ok_or(BAD_RESPONSE)?;
    let has = |required: &str| {
        scope
            .split_ascii_whitespace()
            .any(|granted| granted.eq_ignore_ascii_case(required))
    };
    let complete = match service {
        Service::Google => has(GOOGLE_MAIL_SCOPE),
        // Sin permiso de envío se puede leer: eso lo avisa la comprobación de SMTP.
        Service::Microsoft => has(MICROSOFT_IMAP_SCOPE),
    };
    if complete {
        Ok(())
    } else {
        Err(MISSING_SCOPE)
    }
}

// El id_token llega directamente del endpoint de token por TLS; solo leemos sus claims
// y no verificamos la firma porque no se presenta ante un tercero.
fn id_token_email(id_token: Option<&serde_json::Value>, service: Service) -> Option<String> {
    let token = id_token?.as_str()?;
    let mut segments = token.split('.');
    segments.next()?;
    let payload = segments.next()?;
    segments.next()?;
    if segments.next().is_some() {
        return None;
    }
    let bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(payload.trim_end_matches('='))
        .ok()?;
    let claims: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
    if let Some(email) = claims.get("email").and_then(|field| field.as_str()) {
        if super::address(email).is_ok() {
            return Some(email.to_string());
        }
    }
    if service == Service::Microsoft {
        if let Some(preferred) = claims
            .get("preferred_username")
            .and_then(|field| field.as_str())
        {
            if super::address(preferred).is_ok() {
                return Some(preferred.to_string());
            }
        }
    }
    None
}

fn agent() -> Result<ureq::Agent> {
    let mut tls = native_tls::TlsConnector::builder();
    tls.min_protocol_version(Some(native_tls::Protocol::Tlsv12));
    let tls = tls.build().map_err(|_| NETWORK)?;
    Ok(ureq::AgentBuilder::new()
        .redirects(0)
        .timeout_connect(TIMEOUT)
        .timeout_read(TIMEOUT)
        .timeout_write(TIMEOUT)
        .timeout(TIMEOUT)
        .tls_connector(Arc::new(tls))
        .build())
}

/// Si falla no se corta el acceso: queda la dirección escrita, que IMAP comprueba después.
fn profile_email(endpoint: &str, access: &str) -> Option<String> {
    let response = agent()
        .ok()?
        .get(endpoint)
        .set("Accept", "application/json")
        .set("Authorization", &format!("Bearer {access}"))
        .call()
        .ok()?;
    let data = read_body(response).ok()?;
    let value: serde_json::Value = serde_json::from_slice(&data).ok()?;
    let email = value.get("emailAddress")?.as_str()?;
    super::address(email).ok()?;
    Some(email.to_string())
}

fn token_request(endpoint: &str, form: &str) -> Result<serde_json::Value> {
    let response = agent()?
        .post(endpoint)
        .set("Content-Type", "application/x-www-form-urlencoded")
        .set("Accept", "application/json")
        .send_bytes(form.as_bytes());
    match response {
        Ok(response) => {
            let status = response.status();
            if (200..300).contains(&status) {
                let data = read_body(response)?;
                serde_json::from_slice(&data).map_err(|_| BAD_RESPONSE)
            } else if status == 400 || status == 401 {
                let data = read_body(response)?;
                Err(token_error(&data))
            } else {
                Err(status_error(status))
            }
        }
        Err(ureq::Error::Status(code, response)) if code == 400 || code == 401 => {
            let data = read_body(response)?;
            Err(token_error(&data))
        }
        Err(ureq::Error::Status(code, _)) => Err(status_error(code)),
        Err(ureq::Error::Transport(_)) => Err(NETWORK),
    }
}

fn read_body(response: ureq::Response) -> Result<Vec<u8>> {
    let mut data = Vec::new();
    response
        .into_reader()
        .take((MAX_RESPONSE_BYTES + 1) as u64)
        .read_to_end(&mut data)
        .map_err(|_| BAD_RESPONSE)?;
    if data.len() > MAX_RESPONSE_BYTES {
        return Err(LONG_RESPONSE);
    }
    Ok(data)
}

fn token_error(data: &[u8]) -> &'static str {
    let Ok(value) = serde_json::from_slice::<serde_json::Value>(data) else {
        return REJECTED;
    };
    match value.get("error").and_then(|field| field.as_str()) {
        Some("invalid_grant") => SIGN_IN_AGAIN,
        Some("invalid_client") | Some("unauthorized_client") => INVALID_CLIENT,
        Some("access_denied") => DENIED,
        _ => REJECTED,
    }
}

fn status_error(code: u16) -> &'static str {
    match code {
        300..=399 => REDIRECTED,
        500..=599 => UNAVAILABLE,
        400..=499 => REJECTED,
        _ => BAD_RESPONSE,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use std::io::{Read, Write};
    use std::net::{Shutdown, TcpListener, TcpStream};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;
    use std::thread;
    use std::time::{Duration, Instant, SystemTime};

    fn client(id: &str, secret: Option<&str>) -> Client {
        Client {
            id: id.into(),
            secret: secret.map(str::to_string),
        }
    }

    fn json_response(status: &str, body: &str) -> String {
        format!(
            "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )
    }

    fn jwt(payload: serde_json::Value) -> String {
        let header = base64::engine::general_purpose::URL_SAFE_NO_PAD
            .encode(b"{\"alg\":\"none\",\"typ\":\"JWT\"}");
        let payload = base64::engine::general_purpose::URL_SAFE_NO_PAD
            .encode(serde_json::to_vec(&payload).unwrap());
        format!("{header}.{payload}.firma")
    }

    fn token_server(reply: String) -> (String, thread::JoinHandle<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let handle = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let mut buffer = Vec::new();
            let mut chunk = [0u8; 1024];
            let (header_end, content_length) = loop {
                let read = stream.read(&mut chunk).unwrap();
                assert!(read > 0, "conexión cerrada antes de la petición");
                buffer.extend_from_slice(&chunk[..read]);
                if let Some(position) = buffer.windows(4).position(|w| w == b"\r\n\r\n") {
                    let head = String::from_utf8_lossy(&buffer[..position]);
                    let length = head
                        .lines()
                        .find_map(|line| {
                            let (name, value) = line.split_once(':')?;
                            if name.eq_ignore_ascii_case("content-length") {
                                value.trim().parse::<usize>().ok()
                            } else {
                                None
                            }
                        })
                        .unwrap_or(0);
                    break (position + 4, length);
                }
            };
            while buffer.len() < header_end + content_length {
                let read = stream.read(&mut chunk).unwrap();
                assert!(read > 0, "cuerpo incompleto");
                buffer.extend_from_slice(&chunk[..read]);
            }
            let request =
                String::from_utf8_lossy(&buffer[..header_end + content_length]).to_string();
            let _ = stream.write_all(reply.as_bytes());
            let _ = stream.flush();
            request
        });
        (format!("http://{address}/token"), handle)
    }

    fn form_pairs(sent: &str) -> HashMap<String, String> {
        let body = sent
            .split_once("\r\n\r\n")
            .map(|(_, body)| body)
            .unwrap_or("");
        url::form_urlencoded::parse(body.as_bytes())
            .into_owned()
            .collect()
    }

    fn browser_get(port: u16, target: &str) -> String {
        let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        write!(
            stream,
            "GET {target} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n"
        )
        .unwrap();
        stream.flush().unwrap();
        let mut response = Vec::new();
        stream.read_to_end(&mut response).unwrap();
        String::from_utf8_lossy(&response).into_owned()
    }

    fn local_flow(service: Service, client: &Client, email: &str, token_url: String) -> Flow {
        let mut endpoints = service.endpoints();
        endpoints.token = token_url;
        // Ninguna prueba sale a Internet: quien quiera perfil lo pone a mano.
        endpoints.profile = None;
        Flow::start_with(service, client.clone(), email, endpoints).unwrap()
    }

    struct SignIn {
        result: super::Result<Grant>,
        sent: String,
        page: String,
        url: String,
        redirect_uri: String,
        code: String,
        verifier: String,
    }

    fn complete_sign_in(service: Service, client: &Client, written: &str, reply: String) -> SignIn {
        let (token_url, handle) = token_server(reply);
        let flow = local_flow(service, client, written, token_url);
        let port = flow.listener.local_addr().unwrap().port();
        let state = flow.state.clone();
        let url = flow.url().to_string();
        let redirect_uri = flow.redirect_uri.clone();
        let verifier = flow.verifier.clone();
        let code = "CODIGO-FICTICIO-123".to_string();
        let target = format!("/?code={code}&state={state}");
        let browser = thread::spawn(move || browser_get(port, &target));
        let cancel = AtomicBool::new(false);
        let result = flow.finish(&cancel);
        let sent = handle.join().unwrap();
        let page = browser.join().unwrap();
        SignIn {
            result,
            sent,
            page,
            url,
            redirect_uri,
            code,
            verifier,
        }
    }

    fn finish_with_target(flow: Flow, target: String) -> (super::Result<Grant>, String) {
        let port = flow.listener.local_addr().unwrap().port();
        let browser = thread::spawn(move || browser_get(port, &target));
        let cancel = AtomicBool::new(false);
        let result = flow.finish(&cancel);
        let page = browser.join().unwrap();
        (result, page)
    }

    fn refresh_with(
        service: Service,
        client: &Client,
        reply: String,
    ) -> (super::Result<Grant>, String) {
        let (token_url, handle) = token_server(reply);
        let endpoints = Endpoints {
            authorize: "https://example.invalid/auth".into(),
            token: token_url,
            profile: None,
        };
        let result = refresh_at(
            service,
            client,
            "ana@example.org",
            "refresco-viejo",
            &endpoints,
        );
        let sent = handle.join().unwrap();
        (result, sent)
    }

    #[test]
    fn authorize_urls_have_pkce_scopes_and_hints() {
        let client = client("cliente-ficticio", None);
        let cases = [
            (
                Service::Google,
                "accounts.google.com",
                "/o/oauth2/v2/auth",
                GOOGLE_SCOPE,
                "127.0.0.1",
            ),
            (
                Service::Microsoft,
                "login.microsoftonline.com",
                "/common/oauth2/v2.0/authorize",
                MICROSOFT_SCOPE,
                "localhost",
            ),
        ];
        for (service, host, path, scope, redirect_host) in cases {
            let flow = Flow::start(service, &client, "ana@example.org").unwrap();
            let url = Url::parse(flow.url()).unwrap();
            assert_eq!(url.scheme(), "https");
            assert_eq!(url.host_str(), Some(host));
            assert_eq!(url.path(), path);
            let query: HashMap<_, _> = url.query_pairs().into_owned().collect();
            assert_eq!(query.get("response_type").map(String::as_str), Some("code"));
            assert_eq!(
                query.get("client_id").map(String::as_str),
                Some("cliente-ficticio")
            );
            assert_eq!(query.get("scope").map(String::as_str), Some(scope));
            assert_eq!(
                query.get("login_hint").map(String::as_str),
                Some("ana@example.org")
            );
            assert_eq!(
                query.get("code_challenge_method").map(String::as_str),
                Some("S256")
            );
            let port = flow.listener.local_addr().unwrap().port();
            assert_eq!(
                query.get("redirect_uri").map(String::as_str),
                Some(format!("http://{redirect_host}:{port}/").as_str())
            );
            assert_eq!(flow.verifier.len(), 43);
            assert_eq!(flow.state.len(), 43);
            assert!(flow
                .verifier
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_'));
            let expected = base64::engine::general_purpose::URL_SAFE_NO_PAD
                .encode(sha2::Sha256::digest(flow.verifier.as_bytes()));
            assert_eq!(
                query.get("code_challenge").map(String::as_str),
                Some(expected.as_str())
            );
            if service == Service::Google {
                assert_eq!(
                    query.get("access_type").map(String::as_str),
                    Some("offline")
                );
                assert_eq!(query.get("prompt").map(String::as_str), Some("consent"));
            } else {
                assert!(!query.contains_key("access_type"));
                assert!(!query.contains_key("prompt"));
            }
        }
        let empty = Flow::start(Service::Google, &client, "").unwrap();
        let url = Url::parse(empty.url()).unwrap();
        let query: HashMap<_, _> = url.query_pairs().into_owned().collect();
        assert!(!query.contains_key("login_hint"));
    }

    #[test]
    fn signs_in_with_google_and_microsoft() {
        let google_client = client("cliente-google", Some("secreto-google"));
        let google_reply = json_response(
            "200 OK",
            &serde_json::json!({
                "access_token": "acceso-google",
                "token_type": "bearer",
                "expires_in": 3600,
                "refresh_token": "refresco-google",
                "scope": GOOGLE_SCOPE,
                "id_token": jwt(serde_json::json!({"email": "otra@example.org"})),
            })
            .to_string(),
        );
        let google = complete_sign_in(
            Service::Google,
            &google_client,
            "escrito@example.org",
            google_reply,
        );
        assert!(google.page.starts_with("HTTP/1.1 200 OK"));
        assert!(google.page.contains("Ya puedes volver a Correo."));
        for header in [
            "Content-Length:",
            "Connection: close",
            "Cache-Control: no-store",
            "Referrer-Policy: no-referrer",
            "Content-Security-Policy: default-src 'none'",
        ] {
            assert!(google.page.contains(header), "{header}");
        }
        let grant = google.result.unwrap();
        assert_eq!(grant.email, "otra@example.org");
        assert_eq!(grant.access, "acceso-google");
        assert_eq!(grant.refresh, "refresco-google");
        let left = grant.expires.duration_since(SystemTime::now()).unwrap();
        assert!(left <= Duration::from_secs(3600) && left > Duration::from_secs(3500));
        assert!(google.sent.starts_with("POST /token HTTP/1.1"));
        assert!(google
            .sent
            .to_ascii_lowercase()
            .contains("content-type: application/x-www-form-urlencoded"));
        let params = form_pairs(&google.sent);
        assert_eq!(
            params.get("grant_type").map(String::as_str),
            Some("authorization_code")
        );
        assert_eq!(
            params.get("code").map(String::as_str),
            Some(google.code.as_str())
        );
        assert_eq!(
            params.get("redirect_uri").map(String::as_str),
            Some(google.redirect_uri.as_str())
        );
        assert_eq!(
            params.get("client_id").map(String::as_str),
            Some("cliente-google")
        );
        assert_eq!(
            params.get("client_secret").map(String::as_str),
            Some("secreto-google")
        );
        assert_eq!(
            params.get("code_verifier").map(String::as_str),
            Some(google.verifier.as_str())
        );
        assert!(google.redirect_uri.starts_with("http://127.0.0.1:"));
        assert!(google.redirect_uri.ends_with('/'));
        let auth = Url::parse(&google.url).unwrap();
        let query: HashMap<_, _> = auth.query_pairs().into_owned().collect();
        assert_eq!(
            query.get("redirect_uri").map(String::as_str),
            Some(google.redirect_uri.as_str())
        );
        let expected = base64::engine::general_purpose::URL_SAFE_NO_PAD
            .encode(sha2::Sha256::digest(google.verifier.as_bytes()));
        assert_eq!(
            query.get("code_challenge").map(String::as_str),
            Some(expected.as_str())
        );

        let microsoft_client = client("cliente-ms", None);
        let microsoft_reply = json_response(
            "200 OK",
            &serde_json::json!({
                "access_token": "acceso-ms",
                "token_type": "Bearer",
                "expires_in": 1800,
                "refresh_token": "refresco-ms",
                "scope": MICROSOFT_SCOPE,
                "id_token": jwt(serde_json::json!({"preferred_username": "cuenta@outlook.com"})),
            })
            .to_string(),
        );
        let microsoft = complete_sign_in(
            Service::Microsoft,
            &microsoft_client,
            "escrito@example.org",
            microsoft_reply,
        );
        assert!(microsoft.page.starts_with("HTTP/1.1 200 OK"));
        let grant = microsoft.result.unwrap();
        assert_eq!(grant.email, "cuenta@outlook.com");
        assert_eq!(grant.access, "acceso-ms");
        assert_eq!(grant.refresh, "refresco-ms");
        let params = form_pairs(&microsoft.sent);
        assert_eq!(
            params.get("redirect_uri").map(String::as_str),
            Some(microsoft.redirect_uri.as_str())
        );
        assert!(microsoft.redirect_uri.starts_with("http://localhost:"));
        assert!(microsoft.redirect_uri.ends_with('/'));
        assert_eq!(
            params.get("client_id").map(String::as_str),
            Some("cliente-ms")
        );
        assert!(!params.contains_key("client_secret"));
        assert_eq!(
            params.get("code_verifier").map(String::as_str),
            Some(microsoft.verifier.as_str())
        );
    }

    #[test]
    fn google_asks_once_and_takes_the_address_from_the_gmail_profile() {
        // Los permisos de identidad son los que añaden la segunda pantalla.
        assert_eq!(GOOGLE_SCOPE, "https://mail.google.com/");
        let sign_in = |profile_reply: String, written: &str| {
            let (token_url, token) = token_server(json_response(
                "200 OK",
                &serde_json::json!({
                    "access_token": "acceso-google",
                    "token_type": "Bearer",
                    "expires_in": 3600,
                    "refresh_token": "refresco-google",
                    "scope": GOOGLE_SCOPE,
                })
                .to_string(),
            ));
            let (profile_url, profile) = token_server(profile_reply);
            let mut flow = local_flow(Service::Google, &client("c", None), written, token_url);
            flow.endpoints.profile = Some(profile_url);
            let target = format!("/?code=CODIGO&state={}", flow.state);
            let (result, _) = finish_with_target(flow, target);
            token.join().unwrap();
            (result, profile.join().unwrap())
        };
        let (grant, sent) = sign_in(
            json_response("200 OK", r#"{"emailAddress":"elegida@example.org"}"#),
            "",
        );
        assert_eq!(grant.unwrap().email, "elegida@example.org");
        assert!(sent.starts_with("GET "));
        assert!(sent.contains("Authorization: Bearer acceso-google"));

        // Sin perfil sirve la dirección escrita; sin ninguna de las dos se explica.
        let denied = || json_response("403 Forbidden", "{}");
        let (grant, _) = sign_in(denied(), "escrita@example.org");
        assert_eq!(grant.unwrap().email, "escrita@example.org");
        let (grant, _) = sign_in(denied(), "");
        assert_eq!(grant.err(), Some(NO_EMAIL));
        let (grant, _) = sign_in(json_response("200 OK", r#"{"emailAddress":"a\r\nb"}"#), "");
        assert_eq!(grant.err(), Some(NO_EMAIL));
    }

    #[test]
    fn ignores_bad_state_route_and_dropped_connection_then_accepts_valid_callback() {
        let reply = json_response(
            "200 OK",
            &serde_json::json!({
                "access_token": "acceso-bueno",
                "token_type": "Bearer",
                "expires_in": 3600,
                "refresh_token": "refresco-bueno",
            })
            .to_string(),
        );
        let (token_url, handle) = token_server(reply);
        let flow = local_flow(
            Service::Google,
            &client("cliente", None),
            "escrito@example.org",
            token_url,
        );
        let port = flow.listener.local_addr().unwrap().port();
        let state = flow.state.clone();
        let cancel = Arc::new(AtomicBool::new(false));
        let finishing = thread::spawn(move || flow.finish(cancel.as_ref()));

        let page = browser_get(port, "/favicon.ico");
        assert!(page.starts_with("HTTP/1.1 404 Not Found"));
        assert!(page.contains("No se ha iniciado sesión. Vuelve a Correo."));
        assert!(page.contains("Cache-Control: no-store"));
        assert!(page.contains("Content-Security-Policy: default-src 'none'"));

        let page = browser_get(port, "/?code=CODIGO-MALO&state=incorrecto");
        assert!(page.starts_with("HTTP/1.1 400 Bad Request"));
        assert!(page.contains("No se ha iniciado sesión. Vuelve a Correo."));
        assert!(!page.contains("CODIGO-MALO"));
        assert!(!page.contains("incorrecto"));

        {
            let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
            stream.write_all(b"GET /?code=parcial&state=").unwrap();
            stream.shutdown(Shutdown::Write).unwrap();
            let mut buffer = [0u8; 16];
            let _ = stream.read(&mut buffer);
        }

        let page = browser_get(port, &format!("/?code=CODIGO-BUENO&state={state}"));
        assert!(page.starts_with("HTTP/1.1 200 OK"));
        assert!(page.contains("Ya puedes volver a Correo."));

        let grant = finishing.join().unwrap().unwrap();
        assert_eq!(grant.email, "escrito@example.org");
        assert_eq!(grant.refresh, "refresco-bueno");
        let sent = handle.join().unwrap();
        let params = form_pairs(&sent);
        assert_eq!(params.get("code").map(String::as_str), Some("CODIGO-BUENO"));
    }

    #[test]
    fn cancels_quickly() {
        let flow = Flow::start(Service::Google, &client("cliente", None), "").unwrap();
        let cancel = Arc::new(AtomicBool::new(false));
        let flag = cancel.clone();
        let setter = thread::spawn(move || {
            thread::sleep(Duration::from_millis(150));
            flag.store(true, Ordering::Relaxed);
        });
        let started = Instant::now();
        let error = flow.finish(cancel.as_ref()).err().unwrap();
        setter.join().unwrap();
        assert_eq!(error, CANCELLED);
        assert!(started.elapsed() < Duration::from_secs(1));
    }

    #[test]
    fn access_denied_and_other_browser_errors_are_reported() {
        let flow = local_flow(
            Service::Google,
            &client("cliente", None),
            "escrito@example.org",
            "http://127.0.0.1:1/token".into(),
        );
        let state = flow.state.clone();
        let target = format!("/?error=access_denied&state={state}");
        let (result, page) = finish_with_target(flow, target);
        assert!(page.starts_with("HTTP/1.1 400 Bad Request"));
        assert!(page.contains("No se ha iniciado sesión. Vuelve a Correo."));
        assert_eq!(result.err(), Some(DENIED));
        assert_eq!(DENIED, "Has cancelado el acceso en el navegador.");

        let flow = local_flow(
            Service::Google,
            &client("cliente", None),
            "escrito@example.org",
            "http://127.0.0.1:1/token".into(),
        );
        let state = flow.state.clone();
        let target = format!("/?error=temporarily_unavailable&state={state}");
        let (result, page) = finish_with_target(flow, target);
        assert!(page.starts_with("HTTP/1.1 400 Bad Request"));
        assert_eq!(result.err(), Some(AUTH_ERROR));
        assert_ne!(AUTH_ERROR, SIGN_IN_AGAIN);
    }

    #[test]
    fn refresh_rotates_or_keeps_refresh_token() {
        let client = client("cliente-refresco", Some("secreto-refresco"));
        let reply = json_response(
            "200 OK",
            &serde_json::json!({
                "access_token": "acceso-nuevo",
                "token_type": "Bearer",
                "expires_in": 1800,
                "refresh_token": "refresco-nuevo",
            })
            .to_string(),
        );
        let (result, sent) = refresh_with(Service::Google, &client, reply);
        let grant = result.unwrap();
        assert_eq!(grant.email, "ana@example.org");
        assert_eq!(grant.access, "acceso-nuevo");
        assert_eq!(grant.refresh, "refresco-nuevo");
        let params = form_pairs(&sent);
        assert_eq!(
            params.get("grant_type").map(String::as_str),
            Some("refresh_token")
        );
        assert_eq!(
            params.get("refresh_token").map(String::as_str),
            Some("refresco-viejo")
        );
        assert_eq!(
            params.get("client_id").map(String::as_str),
            Some("cliente-refresco")
        );
        assert_eq!(
            params.get("client_secret").map(String::as_str),
            Some("secreto-refresco")
        );
        assert!(!params.contains_key("code_verifier"));

        let reply = json_response(
            "200 OK",
            &serde_json::json!({
                "access_token": "acceso-2",
                "token_type": "bearer",
                "expires_in": 3600,
            })
            .to_string(),
        );
        let (result, sent) = refresh_with(Service::Google, &client, reply);
        let grant = result.unwrap();
        assert_eq!(grant.access, "acceso-2");
        assert_eq!(grant.refresh, "refresco-viejo");
        assert_eq!(grant.email, "ana@example.org");
        let params = form_pairs(&sent);
        assert_eq!(
            params.get("refresh_token").map(String::as_str),
            Some("refresco-viejo")
        );
    }

    #[test]
    fn invalid_grant_asks_to_sign_in_again() {
        let reply = json_response(
            "400 Bad Request",
            "{\"error\":\"invalid_grant\",\"error_description\":\"CODIGO-FICTICIO-123 TOKEN-SECRETO-789\"}",
        );
        let (result, _) = refresh_with(Service::Microsoft, &client("cliente-ms", None), reply);
        let error = result.err().unwrap();
        assert_eq!(error, SIGN_IN_AGAIN);
        assert!(!error.contains("CODIGO-FICTICIO-123"));
        assert!(!error.contains("TOKEN-SECRETO-789"));
        assert!(!error.contains("invalid_grant"));
        assert!(!error.contains("texto del servidor"));
    }

    #[test]
    fn invalid_client_reports_bad_app_registration() {
        for code in ["400 Bad Request", "401 Unauthorized"] {
            for kind in ["invalid_client", "unauthorized_client"] {
                let reply = json_response(
                    code,
                    &serde_json::json!({
                        "error": kind,
                        "error_description": "TOKEN-SECRETO-789",
                    })
                    .to_string(),
                );
                let (result, _) = refresh_with(
                    Service::Google,
                    &client("cliente-malo", Some("secreto-malo")),
                    reply,
                );
                let error = result.err().unwrap();
                assert_eq!(error, INVALID_CLIENT);
                assert!(error.contains("registro de la aplicación"));
                assert!(!error.contains("TOKEN-SECRETO-789"));
                assert!(!error.contains(kind));
            }
        }
    }

    #[test]
    fn unreachable_server_is_a_network_error_not_sign_in_again() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        drop(listener);
        let endpoints = Endpoints {
            authorize: "https://example.invalid/auth".into(),
            token: format!("http://{address}/token"),
            profile: None,
        };
        let result = refresh_at(
            Service::Google,
            &client("cliente", None),
            "ana@example.org",
            "refresco-viejo",
            &endpoints,
        );
        let error = result.err().unwrap();
        assert_eq!(error, NETWORK);
        assert_ne!(error, SIGN_IN_AGAIN);
        assert!(error.contains("red"));
    }

    #[test]
    fn missing_mail_scope_is_explained() {
        let reply = json_response(
            "200 OK",
            &serde_json::json!({
                "access_token": "acceso",
                "token_type": "Bearer",
                "expires_in": 3600,
                "scope": "openid email",
            })
            .to_string(),
        );
        let (result, _) = refresh_with(Service::Google, &client("cliente", None), reply);
        let error = result.err().unwrap();
        assert_eq!(error, MISSING_SCOPE);
        assert!(error.contains("permiso de correo"));

        let reply = json_response(
            "200 OK",
            &serde_json::json!({
                "access_token": "acceso",
                "token_type": "Bearer",
                "expires_in": 3600,
                "scope": "openid https://outlook.office.com/SMTP.Send",
            })
            .to_string(),
        );
        let (result, _) = refresh_with(Service::Microsoft, &client("cliente", None), reply);
        assert_eq!(result.err(), Some(MISSING_SCOPE));
    }

    #[test]
    fn missing_refresh_token_on_sign_in_is_explained() {
        let reply = json_response(
            "200 OK",
            &serde_json::json!({
                "access_token": "acceso-sin-refresco",
                "token_type": "Bearer",
                "expires_in": 3600,
            })
            .to_string(),
        );
        let outcome = complete_sign_in(
            Service::Google,
            &client("cliente", None),
            "escrito@example.org",
            reply,
        );
        assert!(outcome.page.starts_with("HTTP/1.1 200 OK"));
        let error = outcome.result.err().unwrap();
        assert_eq!(error, NO_REFRESH);
        assert!(error.contains("mantener la sesión"));
    }

    #[test]
    fn giant_response_is_rejected() {
        let body = "x".repeat(MAX_RESPONSE_BYTES + 1024);
        let reply = json_response("200 OK", &body);
        let (result, _) = refresh_with(Service::Google, &client("cliente", None), reply);
        assert_eq!(result.err(), Some(LONG_RESPONSE));
    }

    #[test]
    fn token_fields_are_bounded_and_typed() {
        let cases = [
            (
                serde_json::json!({
                    "access_token": "x",
                    "token_type": "Mac",
                    "expires_in": 3600,
                }),
                BAD_TOKEN_TYPE,
            ),
            (
                serde_json::json!({
                    "access_token": "x",
                    "token_type": "Bearer",
                    "expires_in": "pronto",
                }),
                BAD_EXPIRES,
            ),
            (
                serde_json::json!({
                    "access_token": "",
                    "token_type": "Bearer",
                    "expires_in": 3600,
                }),
                BAD_TOKEN,
            ),
            (
                serde_json::json!({
                    "access_token": "a b",
                    "token_type": "Bearer",
                    "expires_in": 3600,
                }),
                BAD_TOKEN,
            ),
            (
                serde_json::json!({
                    "access_token": "x".repeat(MAX_TOKEN_BYTES + 1),
                    "token_type": "Bearer",
                    "expires_in": 3600,
                }),
                BAD_TOKEN,
            ),
            (
                serde_json::json!({
                    "access_token": "x",
                    "token_type": "Bearer",
                    "expires_in": 3600,
                    "refresh_token": "r\nmalo",
                }),
                BAD_TOKEN,
            ),
        ];
        for (body, expected) in cases {
            let reply = json_response("200 OK", &body.to_string());
            let (result, _) = refresh_with(Service::Google, &client("cliente", None), reply);
            assert_eq!(result.err(), Some(expected), "{body}");
        }

        let reply = json_response(
            "200 OK",
            "{\"access_token\":\"acceso\",\"token_type\":\"BEARER\"}",
        );
        let (result, _) = refresh_with(Service::Google, &client("cliente", None), reply);
        let grant = result.unwrap();
        assert_eq!(grant.access, "acceso");
        let left = grant.expires.duration_since(SystemTime::now()).unwrap();
        assert!(left <= Duration::from_secs(3600) && left > Duration::from_secs(3500));
    }

    #[test]
    fn long_sessions_are_shortened_and_reading_alone_is_enough() {
        let reply = json_response(
            "200 OK",
            &serde_json::json!({
                "access_token": "x",
                "token_type": "Bearer",
                "expires_in": 100_000,
                "scope": MICROSOFT_IMAP_SCOPE.to_ascii_lowercase(),
            })
            .to_string(),
        );
        let (result, _) = refresh_with(Service::Microsoft, &client("cliente", None), reply);
        let left = result
            .unwrap()
            .expires
            .duration_since(SystemTime::now())
            .unwrap();
        assert!(left <= Duration::from_secs(MAX_EXPIRES));
    }

    #[test]
    fn a_dripping_connection_cannot_hold_the_sign_in() {
        let flow = Flow::start(Service::Google, &client("cliente", None), "").unwrap();
        let port = flow.listener.local_addr().unwrap().port();
        let dripping = thread::spawn(move || {
            let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
            for _ in 0..40 {
                if stream.write_all(b"G").is_err() {
                    break;
                }
                thread::sleep(Duration::from_millis(100));
            }
        });
        let cancel = Arc::new(AtomicBool::new(false));
        let flag = cancel.clone();
        thread::spawn(move || {
            thread::sleep(Duration::from_millis(300));
            flag.store(true, Ordering::Relaxed);
        });
        let started = Instant::now();
        assert_eq!(flow.finish(&cancel).err(), Some(CANCELLED));
        assert!(started.elapsed() < Duration::from_secs(3));
        dripping.join().unwrap();
    }

    #[test]
    fn errors_never_leak_code_token_or_server_text() {
        let (token_url, handle) = token_server(json_response(
            "200 OK",
            &serde_json::json!({
                "access_token": "TOKEN-SECRETO-789\n",
                "token_type": "Bearer",
                "expires_in": 3600,
            })
            .to_string(),
        ));
        let flow = local_flow(
            Service::Google,
            &client("cliente", None),
            "escrito@example.org",
            token_url,
        );
        let port = flow.listener.local_addr().unwrap().port();
        let state = flow.state.clone();
        let code = "CODIGO-FICTICIO-123";
        let target = format!("/?code={code}&state={state}");
        let browser = thread::spawn(move || browser_get(port, &target));
        let cancel = AtomicBool::new(false);
        let error = flow.finish(&cancel).err().unwrap();
        let sent = handle.join().unwrap();
        let page = browser.join().unwrap();
        assert_eq!(error, BAD_TOKEN);
        assert!(!error.contains("TOKEN-SECRETO-789"));
        assert!(!error.contains(code));
        assert!(!page.contains(code));
        let params = form_pairs(&sent);
        assert_eq!(params.get("code").map(String::as_str), Some(code));

        let reply = json_response(
            "500 Internal Server Error",
            "texto-del-servidor CODIGO-FICTICIO-123 TOKEN-SECRETO-789",
        );
        let (result, _) = refresh_with(Service::Google, &client("cliente", None), reply);
        let error = result.err().unwrap();
        assert_eq!(error, UNAVAILABLE);
        assert!(!error.contains("texto-del-servidor"));
        assert!(!error.contains("CODIGO-FICTICIO-123"));
        assert!(!error.contains("TOKEN-SECRETO-789"));
    }
}
