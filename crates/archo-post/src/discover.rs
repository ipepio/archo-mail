//! Del correo a los servidores y al modo de acceso, sin pedir puertos a la persona.
use super::{address, hostname, Result};
use quick_xml::events::{BytesStart, Event};
use quick_xml::Reader;
use std::io::Read;
use std::net::IpAddr;
use std::sync::Arc;
use std::time::Duration;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    Google,
    Microsoft,
    /// Contraseña de aplicación creada en la web del proveedor.
    AppPassword,
    /// Proton Mail Bridge en este equipo.
    Bridge,
    Password,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    pub name: String,
    pub access: Access,
    pub imap: String,
    pub smtp: String,
    pub starttls: bool,
    /// Página oficial donde crear la contraseña de aplicación o consultar el alta.
    pub help: Option<&'static str>,
}

const BASE: &str = "https://autoconfig.thunderbird.net/v1.1";
const TIMEOUT: Duration = Duration::from_secs(8);
const MAX_BODY: usize = 64 * 1024;
const INVALID: &str = "Escribe una dirección de correo válida.";
const MANUAL: &str =
    "No se pudo consultar la configuración del proveedor. Configura los servidores a mano.";
const WANTED_USER: &str = "%EMAILADDRESS%";
const HELP_GOOGLE: &str = "https://support.google.com/accounts/answer/185833";
const HELP_APPLE: &str = "https://support.apple.com/en-us/102654";
const HELP_ZOHO: &str = "https://www.zoho.com/mail/help/imap-access.html";
const HELP_YAHOO: &str = "https://help.yahoo.com/kb/SLN15241.html";
const HELP_BRIDGE: &str = "https://proton.me/mail/bridge";

/// Dominios conocidos. No usa la red.
pub fn known(email: &str) -> Option<Found> {
    provider(&domain_of(email)?)
}

/// `known` y, si no basta, la base pública de Thunderbird. Solo se envía el dominio.
pub fn lookup(email: &str) -> Result<Option<Found>> {
    lookup_in(BASE, email)
}

/// La URL base es un parámetro para poder probar contra un servidor local sin salir a internet.
fn lookup_in(base: &str, email: &str) -> Result<Option<Found>> {
    let domain = domain_of(email).ok_or(INVALID)?;
    if let Some(found) = provider(&domain) {
        return Ok(Some(found));
    }
    // A la base pública solo va un dominio ASCII con punto que no sea una IP.
    let domain = query_domain(&domain).ok_or(MANUAL)?;
    let url = format!("{base}/{domain}");

    let mut tls = native_tls::TlsConnector::builder();
    tls.min_protocol_version(Some(native_tls::Protocol::Tlsv12));
    let tls = tls.build().map_err(|_| MANUAL)?;
    let agent = ureq::AgentBuilder::new()
        .redirects(0)
        .timeout_connect(TIMEOUT)
        .timeout_read(TIMEOUT)
        .timeout_write(TIMEOUT)
        .timeout(TIMEOUT)
        .tls_connector(Arc::new(tls))
        .build();
    let response = match agent.get(&url).set("Accept", "application/xml").call() {
        Ok(response) => response,
        Err(ureq::Error::Status(404, _)) => return Ok(None),
        Err(_) => return Err(MANUAL),
    };
    match response.status() {
        200 => {}
        404 => return Ok(None),
        // Una redirección o un error del directorio no se siguen: mejor pedir los datos a mano.
        _ => return Err(MANUAL),
    }

    let mut body = Vec::new();
    response
        .into_reader()
        .take(MAX_BODY as u64 + 1)
        .read_to_end(&mut body)
        .map_err(|_| MANUAL)?;
    if body.len() > MAX_BODY {
        return Err(MANUAL);
    }
    let Ok(xml) = String::from_utf8(body) else {
        return Ok(None);
    };
    Ok(parse(&xml, domain))
}

/// Dominio en minúsculas de una dirección válida.
fn domain_of(email: &str) -> Option<String> {
    // Solo se perdonan espacios alrededor; un salto de línea es una dirección inválida.
    let email = email.trim_matches(' ');
    if email.chars().any(char::is_control) {
        return None;
    }
    address(email).ok()?;
    let (_, domain) = email.rsplit_once('@')?;
    let domain = domain.to_ascii_lowercase();
    (!domain.is_empty()).then_some(domain)
}

/// Dominio que se puede pedir a la base pública: ASCII, con punto, no es una IP.
fn query_domain(domain: &str) -> Option<&str> {
    let last = domain.rsplit('.').next()?;
    if !domain.is_ascii()
        || !domain.contains('.')
        || domain.parse::<IpAddr>().is_ok()
        || !hostname(domain)
        || !last.bytes().any(|b| b.is_ascii_alphabetic())
    {
        return None;
    }
    Some(domain)
}

fn google() -> Found {
    Found {
        name: "Gmail".into(),
        access: Access::Google,
        imap: "imap.gmail.com".into(),
        smtp: "smtp.gmail.com".into(),
        starttls: true,
        help: Some(HELP_GOOGLE),
    }
}

fn microsoft() -> Found {
    Found {
        name: "Outlook.com".into(),
        access: Access::Microsoft,
        imap: "outlook.office365.com".into(),
        smtp: "smtp-mail.outlook.com".into(),
        starttls: true,
        help: None,
    }
}

fn zoho(region: &str) -> Found {
    Found {
        name: "Zoho".into(),
        access: Access::AppPassword,
        imap: format!("imap.{region}"),
        smtp: format!("smtp.{region}"),
        starttls: true,
        help: Some(HELP_ZOHO),
    }
}

fn provider(domain: &str) -> Option<Found> {
    Some(match domain {
        "gmail.com" | "googlemail.com" => google(),
        // Los demás países (hotmail.fr, live.nl…) salen de la base pública por su servidor.
        "outlook.com" | "outlook.es" | "hotmail.com" | "hotmail.es" | "live.com" | "msn.com" => {
            microsoft()
        }
        "icloud.com" | "me.com" | "mac.com" => Found {
            name: "iCloud".into(),
            access: Access::AppPassword,
            imap: "imap.mail.me.com".into(),
            smtp: "smtp.mail.me.com".into(),
            starttls: true,
            help: Some(HELP_APPLE),
        },
        "zoho.com" | "zohomail.com" => zoho("zoho.com"),
        "zoho.eu" | "zohomail.eu" => zoho("zoho.eu"),
        "zoho.in" | "zohomail.in" => zoho("zoho.in"),
        "yahoo.com" | "yahoo.es" | "ymail.com" => Found {
            name: "Yahoo".into(),
            access: Access::AppPassword,
            imap: "imap.mail.yahoo.com".into(),
            smtp: "smtp.mail.yahoo.com".into(),
            starttls: true,
            help: Some(HELP_YAHOO),
        },
        "fastmail.com" => Found {
            name: "Fastmail".into(),
            access: Access::AppPassword,
            imap: "imap.fastmail.com".into(),
            smtp: "smtp.fastmail.com".into(),
            starttls: false,
            help: None,
        },
        "proton.me" | "protonmail.com" | "pm.me" => Found {
            name: "Proton Bridge".into(),
            access: Access::Bridge,
            imap: "127.0.0.1:1143".into(),
            smtp: "127.0.0.1:1025".into(),
            starttls: false,
            help: Some(HELP_BRIDGE),
        },
        _ => return None,
    })
}

/// Proveedor conocido al que pertenece un servidor IMAP.
fn hosted(imap: &str) -> Option<Found> {
    [
        "gmail.com",
        "outlook.com",
        "icloud.com",
        "yahoo.com",
        "zoho.com",
        "zoho.eu",
        "zoho.in",
    ]
    .into_iter()
    .filter_map(provider)
    .find(|found| found.imap == imap)
}

/// Campo de texto que se está leyendo dentro del XML.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Field {
    None,
    Display,
    Host,
    Port,
    Socket,
    User,
    Auth,
}

/// Servidor en construcción mientras se recorre su bloque.
#[derive(Default)]
struct Candidate {
    host: String,
    port: u16,
    socket: String,
    user: String,
    auth: Vec<String>,
}

impl Candidate {
    fn valid(&self) -> bool {
        hostname(&self.host) && self.port > 0 && !self.user.is_empty()
    }
}

fn attribute(element: &BytesStart, key: &[u8]) -> Option<String> {
    element
        .attributes()
        .flatten()
        .find(|attribute| attribute.key.as_ref() == key)
        .and_then(|attribute| {
            attribute
                .normalized_value(quick_xml::XmlVersion::Implicit1_0)
                .ok()
        })
        .map(|value| value.into_owned())
}

/// "host" si el puerto es el de siempre o "host:puerto" si no.
fn endpoint(host: &str, port: u16, default: u16) -> String {
    if port == default {
        host.to_string()
    } else {
        format!("{host}:{port}")
    }
}

/// Nombre visible sin controles y acotado; si no sirve, el dominio.
fn clean_name(raw: &str, domain: &str) -> String {
    let clean: String = raw.chars().filter(|c| !c.is_control()).collect();
    let clean: String = clean.trim().chars().take(60).collect();
    let clean = clean.trim();
    if clean.is_empty() {
        domain.to_string()
    } else {
        clean.to_string()
    }
}

/// Lee el XML de autoconfig sin resolver DTD ni entidades externas. Cualquier duda es `None`.
fn parse(xml: &str, domain: &str) -> Option<Found> {
    let mut reader = Reader::from_str(xml);
    reader.config_mut().expand_empty_elements = true;

    let mut display = String::new();
    let mut imap: Option<Candidate> = None;
    let mut smtp: Option<Candidate> = None;
    // 0: fuera de un servidor; 1: dentro del IMAP elegido; 2: dentro del SMTP elegido.
    let mut open = 0u8;
    let mut current = Candidate::default();
    let mut field = Field::None;
    let mut text = String::new();

    loop {
        match reader.read_event() {
            Ok(Event::Eof) => break,
            Ok(Event::Start(element)) => {
                let name = element.local_name();
                let local: &[u8] = name.as_ref();
                field = Field::None;
                text.clear();
                match local {
                    b"incomingServer" | b"outgoingServer" => {
                        let is_imap = local == b"incomingServer";
                        let wanted = if is_imap { "imap" } else { "smtp" };
                        let taken = if is_imap {
                            imap.is_some()
                        } else {
                            smtp.is_some()
                        };
                        let kind = attribute(&element, b"type")
                            .is_some_and(|value| value.trim().eq_ignore_ascii_case(wanted));
                        if open == 0 && !taken && kind {
                            open = if is_imap { 1 } else { 2 };
                            current = Candidate::default();
                        }
                    }
                    b"displayName" if open == 0 && display.is_empty() => field = Field::Display,
                    _ if open != 0 => {
                        field = match local {
                            b"hostname" => Field::Host,
                            b"port" => Field::Port,
                            b"socketType" => Field::Socket,
                            b"username" => Field::User,
                            b"authentication" => Field::Auth,
                            _ => Field::None,
                        }
                    }
                    _ => {}
                }
            }
            Ok(Event::Text(value)) if field != Field::None => {
                let decoded = value.decode().ok()?;
                text.push_str(&quick_xml::escape::unescape(&decoded).ok()?);
            }
            Ok(Event::CData(value)) if field != Field::None => {
                text.push_str(&value.decode().ok()?);
            }
            // Solo las cinco entidades predefinidas: una entidad de DTD invalida el documento.
            Ok(Event::GeneralRef(reference)) if field != Field::None => {
                match reference.resolve_char_ref().ok()? {
                    Some(character) => text.push(character),
                    None => match reference.decode().ok()?.as_ref() {
                        "amp" => text.push('&'),
                        "lt" => text.push('<'),
                        "gt" => text.push('>'),
                        "quot" => text.push('"'),
                        "apos" => text.push('\''),
                        _ => return None,
                    },
                }
            }
            Ok(Event::End(element)) => {
                let name = element.local_name();
                let local: &[u8] = name.as_ref();
                match field {
                    Field::None => {}
                    Field::Display => display = text.trim().to_string(),
                    Field::Host => current.host = text.trim().to_ascii_lowercase(),
                    Field::Port => current.port = text.trim().parse().unwrap_or(0),
                    Field::Socket => current.socket = text.trim().to_ascii_uppercase(),
                    Field::User => current.user = text.trim().to_string(),
                    Field::Auth => current.auth.push(text.trim().to_ascii_lowercase()),
                }
                field = Field::None;

                if local == b"incomingServer" && open == 1 {
                    // El correo entra siempre cifrado: `plain` no se acepta nunca.
                    if current.valid() && current.socket == "SSL" {
                        imap = Some(std::mem::take(&mut current));
                    }
                    open = 0;
                } else if local == b"outgoingServer" && open == 2 {
                    let secure = current.socket == "SSL" || current.socket == "STARTTLS";
                    if current.valid() && secure {
                        smtp = Some(std::mem::take(&mut current));
                    }
                    open = 0;
                }
            }
            Ok(_) => {}
            Err(_) => return None,
        }
    }

    let imap = imap?;
    let smtp = smtp?;
    if imap.user != WANTED_USER || smtp.user != WANTED_USER {
        return None;
    }
    let name = clean_name(&display, domain);
    // Otro dominio en un proveedor conocido: misma forma de entrar que en su dominio principal.
    if let Some(mut found) = hosted(&imap.host) {
        found.name = name;
        return Some(found);
    }
    let cleartext = |server: &Candidate| {
        server
            .auth
            .iter()
            .any(|method| method == "password-cleartext")
    };
    if !cleartext(&imap) || !cleartext(&smtp) {
        return None;
    }
    let starttls = smtp.socket == "STARTTLS";
    Some(Found {
        name,
        access: Access::Password,
        imap: endpoint(&imap.host, imap.port, 993),
        smtp: endpoint(&smtp.host, smtp.port, if starttls { 587 } else { 465 }),
        starttls,
        help: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::net::TcpListener;
    use std::thread;

    const SERVERS: &str = r#"<incomingServer type="imap">
      <hostname>imap.example.org</hostname>
      <port>993</port>
      <socketType>SSL</socketType>
      <username>%EMAILADDRESS%</username>
      <authentication>password-cleartext</authentication>
    </incomingServer>
    <outgoingServer type="smtp">
      <hostname>smtp.example.org</hostname>
      <port>587</port>
      <socketType>STARTTLS</socketType>
      <username>%EMAILADDRESS%</username>
      <authentication>password-cleartext</authentication>
    </outgoingServer>"#;

    fn config(display: &str, servers: &str) -> String {
        format!(
            r#"<?xml version="1.0"?>
<clientConfig version="1.1">
  <emailProvider id="example.org">
    <domain>example.org</domain>
    <displayName>{display}</displayName>
    {servers}
  </emailProvider>
</clientConfig>"#
        )
    }

    fn reply(status: &str, body: &str) -> String {
        format!(
            "HTTP/1.1 {status}\r\nContent-Type: application/xml\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )
    }

    fn serve_once(answer: String) -> (String, thread::JoinHandle<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let handle = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let mut buffer = Vec::new();
            let mut chunk = [0u8; 1024];
            let end = loop {
                let read = stream.read(&mut chunk).unwrap();
                assert!(read > 0, "conexión cerrada antes de la petición");
                buffer.extend_from_slice(&chunk[..read]);
                if let Some(position) = buffer.windows(4).position(|w| w == b"\r\n\r\n") {
                    break position + 4;
                }
            };
            // Puede que el cliente corte antes de leer todo el cuerpo.
            let _ = stream.write_all(answer.as_bytes());
            let _ = stream.flush();
            String::from_utf8_lossy(&buffer[..end]).to_string()
        });
        (format!("http://{address}/v1.1"), handle)
    }

    #[test]
    fn known_covers_the_supported_providers_without_network() {
        let google = known(" Persona@GMAIL.com ").unwrap();
        assert_eq!(google.access, Access::Google);
        assert_eq!(
            (google.imap.as_str(), google.smtp.as_str()),
            ("imap.gmail.com", "smtp.gmail.com")
        );
        assert!(google.starttls && google.help == Some(HELP_GOOGLE));
        assert_eq!(
            known("persona@googlemail.com").unwrap().access,
            Access::Google
        );

        for domain in [
            "outlook.com",
            "outlook.es",
            "hotmail.com",
            "live.com",
            "msn.com",
        ] {
            let found = known(&format!("persona@{domain}")).unwrap_or_else(|| panic!("{domain}"));
            assert_eq!(found.access, Access::Microsoft, "{domain}");
            assert_eq!(found.imap, "outlook.office365.com");
            assert_eq!(found.smtp, "smtp-mail.outlook.com");
            assert!(found.starttls);
        }

        for domain in ["icloud.com", "me.com", "mac.com"] {
            let found = known(&format!("persona@{domain}")).unwrap();
            assert_eq!(found.access, Access::AppPassword, "{domain}");
            assert_eq!(
                (found.imap.as_str(), found.smtp.as_str()),
                ("imap.mail.me.com", "smtp.mail.me.com")
            );
            assert!(found.starttls);
            assert_eq!(found.help, Some("https://support.apple.com/en-us/102654"));
        }

        for (domain, region) in [
            ("zoho.com", "zoho.com"),
            ("zohomail.com", "zoho.com"),
            ("zoho.eu", "zoho.eu"),
            ("zohomail.eu", "zoho.eu"),
            ("zoho.in", "zoho.in"),
        ] {
            let found = known(&format!("persona@{domain}")).unwrap();
            assert_eq!(found.access, Access::AppPassword, "{domain}");
            assert_eq!(found.imap, format!("imap.{region}"));
            assert_eq!(found.smtp, format!("smtp.{region}"));
            assert!(found.starttls);
            assert_eq!(found.help, Some(HELP_ZOHO));
        }

        for domain in ["yahoo.com", "yahoo.es", "ymail.com"] {
            let found = known(&format!("persona@{domain}")).unwrap();
            assert_eq!(found.access, Access::AppPassword, "{domain}");
            assert_eq!(
                (found.imap.as_str(), found.smtp.as_str()),
                ("imap.mail.yahoo.com", "smtp.mail.yahoo.com")
            );
            assert!(found.starttls);
            assert_eq!(found.help, Some("https://help.yahoo.com/kb/SLN15241.html"));
        }

        let fastmail = known("persona@fastmail.com").unwrap();
        assert_eq!(fastmail.access, Access::AppPassword);
        assert_eq!(
            (fastmail.imap.as_str(), fastmail.smtp.as_str()),
            ("imap.fastmail.com", "smtp.fastmail.com")
        );
        assert!(!fastmail.starttls);

        for domain in ["proton.me", "protonmail.com", "pm.me"] {
            let found = known(&format!("persona@{domain}")).unwrap();
            assert_eq!(found.access, Access::Bridge, "{domain}");
            assert_eq!(
                (found.imap.as_str(), found.smtp.as_str()),
                ("127.0.0.1:1143", "127.0.0.1:1025")
            );
            assert!(!found.starttls);
            assert_eq!(found.help, Some("https://proton.me/mail/bridge"));
        }
    }

    #[test]
    fn known_rejects_spoofed_domains_and_invalid_addresses() {
        for email in [
            "persona@outlook.evil.com",
            "persona@hotmail.evil.com",
            "persona@live.evil.org",
            "persona@gmail.com.evil.org",
            "persona@notgmail.com",
            "persona@outlook",
            "persona@msn.com.example",
            "",
            "gmail.com",
            "persona@",
            "@gmail.com",
            "persona con espacio@gmail.com",
            "persona@gmail.com\r\n",
        ] {
            assert_eq!(known(email), None, "{email:?}");
        }
    }

    #[test]
    fn lookup_sends_only_the_domain_to_the_directory() {
        let (base, handle) = serve_once(reply("200 OK", &config("Correo de Ejemplo", SERVERS)));
        let result = lookup_in(&base, "Persona.Secreta@Example.org");
        let sent = handle.join().unwrap();

        let found = result.unwrap().unwrap();
        assert_eq!(found.name, "Correo de Ejemplo");
        assert_eq!(found.access, Access::Password);
        assert_eq!(found.imap, "imap.example.org");
        assert_eq!(found.smtp, "smtp.example.org");
        assert!(found.starttls && found.help.is_none());
        assert!(sent.starts_with("GET /v1.1/example.org "), "{sent}");
        assert!(
            !sent.contains("Persona") && !sent.contains("secreta") && !sent.contains('@'),
            "{sent}"
        );
    }

    #[test]
    fn lookup_prefers_known_and_refuses_invalid_addresses_without_network() {
        assert_eq!(
            lookup("persona@gmail.com").unwrap().unwrap().access,
            Access::Google
        );
        assert_eq!(lookup("no-es-correo"), Err(INVALID));
        assert!(lookup("   ").is_err());
        assert!(lookup_in("http://127.0.0.1:1/v1.1", "persona@sinpunto").is_err());
        assert!(lookup_in("http://127.0.0.1:1/v1.1", "persona@127.0.0.1").is_err());
        assert!(lookup_in("http://127.0.0.1:1/v1.1", "persona@bücher.de").is_err());
    }

    #[test]
    fn lookup_missing_404_redirects_errors_and_huge_bodies() {
        let (base, handle) = serve_once(reply("404 Not Found", "no hay"));
        assert_eq!(lookup_in(&base, "persona@example.org"), Ok(None));
        handle.join().unwrap();

        let redirect = "HTTP/1.1 302 Found\r\nLocation: http://127.0.0.1:1/v1.1/example.org\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_string();
        let (base, handle) = serve_once(redirect);
        assert_eq!(lookup_in(&base, "persona@example.org"), Err(MANUAL));
        handle.join().unwrap();

        let (base, handle) = serve_once(reply("500 Internal Server Error", "error del servidor"));
        let result = lookup_in(&base, "persona@example.org");
        handle.join().unwrap();
        assert_eq!(result, Err(MANUAL));
        assert!(result.unwrap_err().contains("mano"));

        // Red caída: no hay nada escuchando en ese puerto.
        assert_eq!(
            lookup_in("http://127.0.0.1:1/v1.1", "persona@example.org"),
            Err(MANUAL)
        );

        let huge = config("Gigante", SERVERS).repeat(200);
        assert!(huge.len() > MAX_BODY);
        let (base, handle) = serve_once(reply("200 OK", &huge));
        assert_eq!(lookup_in(&base, "persona@example.org"), Err(MANUAL));
        handle.join().unwrap();
    }

    #[test]
    fn autoconfig_rejects_plain_other_usernames_invalid_hosts_and_broken_xml() {
        let plain = config(
            "Ejemplo",
            &SERVERS.replace(
                "<socketType>SSL</socketType>",
                "<socketType>plain</socketType>",
            ),
        );
        assert_eq!(parse(&plain, "example.org"), None);
        let plain_out = config(
            "Ejemplo",
            &SERVERS.replace(
                "<socketType>STARTTLS</socketType>",
                "<socketType>plain</socketType>",
            ),
        );
        assert_eq!(parse(&plain_out, "example.org"), None);

        let local_part = config(
            "Ejemplo",
            &SERVERS.replace(
                "<username>%EMAILADDRESS%</username>",
                "<username>%EMAILLOCALPART%</username>",
            ),
        );
        assert_eq!(parse(&local_part, "example.org"), None);
        // Uno de los dos servidores con otro usuario también invalida la configuración.
        let smtp_other = SERVERS.replace(
            "<socketType>STARTTLS</socketType>\n      <username>%EMAILADDRESS%</username>",
            "<socketType>STARTTLS</socketType>\n      <username>otro</username>",
        );
        assert_ne!(smtp_other, SERVERS);
        assert_eq!(parse(&config("Ejemplo", &smtp_other), "example.org"), None);

        for host in [
            "imap malo",
            "imap..example.org",
            "-imap.example.org",
            "imap.example.org/x",
            "usuario@imap.example.org",
        ] {
            let bad = config("Ejemplo", &SERVERS.replace("imap.example.org", host));
            assert_eq!(parse(&bad, "example.org"), None, "{host}");
        }
        for port in ["0", "65536", "-1", "mucho", ""] {
            let bad = config(
                "Ejemplo",
                &SERVERS.replace("<port>993</port>", &format!("<port>{port}</port>")),
            );
            assert_eq!(parse(&bad, "example.org"), None, "{port}");
        }
        let algorithm = config("Ejemplo", &SERVERS.replace("password-cleartext", "OAuth2"));
        assert_eq!(parse(&algorithm, "example.org"), None);

        // XML roto o sin los dos servidores: nunca hay pánico.
        for broken in [
            "",
            "no es xml",
            "<clientConfig><emailProvider><domain>example.org</domain>",
            "<clientConfig><emailProvider><domain>example.org</domain></emailProvider></clientConfig>",
            "</clientConfig>",
            "<html><body>no</body></html>",
        ] {
            assert_eq!(parse(broken, "example.org"), None, "{broken:?}");
        }
        let only_imap = config(
            "Ejemplo",
            SERVERS.split("<outgoingServer").next().unwrap_or(SERVERS),
        );
        assert_eq!(parse(&only_imap, "example.org"), None);
        // Entidad de DTD sin expandir.
        let dtd = config("&externa;", SERVERS);
        assert_eq!(parse(&dtd, "example.org"), None);
        assert_eq!(
            parse(
                "<!DOCTYPE x [<!ENTITY externa \"dato\">]><clientConfig>&externa;</clientConfig>",
                "example.org"
            ),
            None
        );
    }

    #[test]
    fn autoconfig_recognizes_other_domains_of_known_providers() {
        let yahoo = SERVERS.replace("imap.example.org", "imap.mail.yahoo.com");
        let found = parse(&config("Yahoo! Mail", &yahoo), "yahoo.example").unwrap();
        assert_eq!(found.access, Access::AppPassword);
        assert_eq!(found.help, Some(HELP_YAHOO));
        assert_eq!(found.smtp, "smtp.mail.yahoo.com");
        assert!(hosted("imap.gmail.com.example.org").is_none());
    }

    #[test]
    fn autoconfig_detects_enterprise_domains_on_google_and_microsoft() {
        let google = config(
            "Empresa",
            &SERVERS.replace("imap.example.org", "imap.gmail.com"),
        );
        let found = parse(&google, "empresa.example").unwrap();
        assert_eq!(found.access, Access::Google);
        assert_eq!(
            (found.imap.as_str(), found.smtp.as_str()),
            ("imap.gmail.com", "smtp.gmail.com")
        );
        assert!(found.starttls && found.name == "Empresa");

        let microsoft = config(
            "Empresa",
            &SERVERS.replace("imap.example.org", "outlook.office365.com"),
        );
        let found = parse(&microsoft, "empresa.example").unwrap();
        assert_eq!(found.access, Access::Microsoft);
        assert_eq!(
            (found.imap.as_str(), found.smtp.as_str()),
            ("outlook.office365.com", "smtp-mail.outlook.com")
        );
        assert!(found.starttls);
    }

    #[test]
    fn autoconfig_keeps_non_default_ports_direct_tls_and_a_clean_name() {
        let direct = config(
            "  Correo\x07 de\x00 Ejemplo  ",
            &SERVERS
                .replace("<port>993</port>", "<port>1993</port>")
                .replace("<port>587</port>", "<port>465</port>")
                .replace(
                    "<socketType>STARTTLS</socketType>",
                    "<socketType>SSL</socketType>",
                ),
        );
        let found = parse(&direct, "example.org").unwrap();
        assert_eq!(found.name, "Correo de Ejemplo");
        assert_eq!(found.imap, "imap.example.org:1993");
        assert_eq!(found.smtp, "smtp.example.org");
        assert!(!found.starttls);

        let long = "x".repeat(200);
        let capped = config(&long, SERVERS);
        assert_eq!(
            parse(&capped, "example.org").unwrap().name.chars().count(),
            60
        );

        let nameless = config("   ", SERVERS);
        assert_eq!(parse(&nameless, "example.org").unwrap().name, "example.org");

        let escaped = config("A &amp; B &#x21;", SERVERS);
        assert_eq!(parse(&escaped, "example.org").unwrap().name, "A & B !");
        let cdata = config("<![CDATA[Correo <raro>]]>", SERVERS);
        assert_eq!(parse(&cdata, "example.org").unwrap().name, "Correo <raro>");

        // STARTTLS en IMAP no se acepta: el correo de entrada va siempre con SSL.
        let tls_in = config(
            "Ejemplo",
            &SERVERS.replace(
                "<socketType>SSL</socketType>",
                "<socketType>STARTTLS</socketType>",
            ),
        );
        assert_eq!(parse(&tls_in, "example.org"), None);
    }

    #[test]
    fn autoconfig_takes_the_first_valid_server_of_each_type() {
        let servers = format!(
            r#"<incomingServer type="pop3">
              <hostname>pop.example.org</hostname>
              <port>995</port>
              <socketType>SSL</socketType>
              <username>%EMAILADDRESS%</username>
              <authentication>password-cleartext</authentication>
            </incomingServer>
            {SERVERS}
            <outgoingServer type="smtp">
              <hostname>smtp2.example.org</hostname>
              <port>465</port>
              <socketType>SSL</socketType>
              <username>%EMAILADDRESS%</username>
              <authentication>password-cleartext</authentication>
            </outgoingServer>"#
        );
        let found = parse(&config("Ejemplo", &servers), "example.org").unwrap();
        assert_eq!(found.imap, "imap.example.org");
        assert_eq!(found.smtp, "smtp.example.org");
        assert!(found.starttls);
    }
}
