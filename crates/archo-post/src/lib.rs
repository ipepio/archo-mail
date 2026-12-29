//! Operaciones bloqueantes, para ejecutar fuera de GTK. Nunca se propagan textos del servidor.
pub mod ai;
pub mod discover;
pub mod html;
mod inbox;
pub mod oauth;
mod providers;
mod send;
mod thread;
#[cfg(feature = "vault")]
pub mod vault;
pub use providers::{Preset, PRESETS};
pub use thread::thread_context;

use std::fs::OpenOptions;
use std::io::{Read, Write};
#[cfg(unix)]
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

pub use inbox::{
    Change, Filter, Folder, FolderKind, Folders, Page, Position, RemoteId, Start, Status, INBOX,
};
pub type Result<T> = std::result::Result<T, &'static str>;
const TIMEOUT: Duration = Duration::from_secs(15);
/// Margen para no empezar una operación con un token a punto de caducar.
const RENEW_BEFORE: Duration = Duration::from_secs(120);
const MAX_FILE: usize = 8 * 1024 * 1024;
const MAX_BODY: usize = 256 * 1024;
const TOO_BIG: &str = "Los adjuntos superan los 8 MiB. Elige un archivo más pequeño.";

/// Una dirección, dos servidores indicados explícitamente y una clave solo en memoria.
pub struct Account {
    email: String,
    password: String,
    imap: Endpoint,
    smtp: Endpoint,
    starttls: bool,
    oauth: bool,
    bridge_cert: Option<Vec<u8>>,
    live: std::sync::Mutex<Option<inbox::Live>>,
    session: Option<Session>,
}

/// Acceso iniciado en el navegador: el token de acceso se renueva cuando va a caducar.
struct Session {
    service: oauth::Service,
    client: oauth::Client,
    grant: std::sync::Mutex<oauth::Grant>,
}

struct Endpoint {
    host: String,
    port: u16,
}

impl Endpoint {
    fn parse(value: &str, default: u16) -> Result<Self> {
        const ERR: &str = "Indica un servidor sin protocolo ni ruta. Puedes añadir el puerto después de dos puntos.";
        let (host, port) = match value.split_once(':') {
            Some((host, port)) => (host, port.parse::<u16>().map_err(|_| ERR)?),
            None => (value, default),
        };
        if !hostname(host) || port == 0 {
            return Err(ERR);
        }
        Ok(Self {
            host: host.into(),
            port,
        })
    }

    fn display(&self, default: u16) -> String {
        if self.port == default {
            self.host.clone()
        } else {
            format!("{}:{}", self.host, self.port)
        }
    }
}

fn hostname(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 253
        && value.split('.').all(|label| {
            !label.is_empty()
                && label.len() <= 63
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
}

fn address(s: &str) -> Result<lettre::Address> {
    if s.len() > 254 || s.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err("Escribe una dirección de correo válida.");
    }
    s.parse()
        .map_err(|_| "Escribe una dirección de correo válida.")
}

impl Account {
    pub fn new(
        email: &str,
        password: String,
        imap: &str,
        smtp: &str,
        starttls: bool,
    ) -> Result<Self> {
        Self::configured(email, password, imap, smtp, starttls, false, None)
    }

    /// Cuenta con sesión de navegador. Un `grant` recuperado del almacén puede llegar sin
    /// token de acceso: se pide al usarlo por primera vez.
    pub fn signed_in(
        service: oauth::Service,
        client: oauth::Client,
        grant: oauth::Grant,
    ) -> Result<Self> {
        let preset = PRESETS
            .iter()
            .find(|p| match service {
                oauth::Service::Google => p.name == "Gmail",
                oauth::Service::Microsoft => p.name == "Outlook.com",
            })
            .ok_or("Proveedor no disponible.")?;
        if grant.refresh.is_empty() {
            return Err(oauth::SIGN_IN_AGAIN);
        }
        let mut account = Self::configured(
            &grant.email,
            // Nunca se usa: con sesión, `secret` devuelve siempre el token vigente.
            "sesion".into(),
            preset.imap,
            preset.smtp,
            preset.starttls,
            true,
            None,
        )?;
        account.session = Some(Session {
            service,
            client,
            grant: std::sync::Mutex::new(grant),
        });
        Ok(account)
    }

    /// Contraseña o token vigente. Puede usar la red para renovar la sesión.
    fn secret(&self) -> Result<String> {
        let Some(session) = &self.session else {
            return Ok(self.password.clone());
        };
        // El cerrojo se mantiene durante la renovación: dos operaciones a la vez no deben
        // gastar dos veces un token de renovación que el servidor puede rotar.
        let mut grant = session.grant.lock().unwrap_or_else(|e| e.into_inner());
        if grant.access.is_empty() || grant.expires <= SystemTime::now() + RENEW_BEFORE {
            *grant = oauth::refresh(
                session.service,
                &session.client,
                &self.email,
                &grant.refresh,
            )?;
        }
        Ok(grant.access.clone())
    }

    /// Token que debe guardarse en el almacén del sistema. Puede cambiar tras cada operación.
    pub fn refresh_token(&self) -> Option<String> {
        let session = self.session.as_ref()?;
        let grant = session.grant.lock().unwrap_or_else(|e| e.into_inner());
        Some(grant.refresh.clone())
    }

    pub fn email(&self) -> &str {
        &self.email
    }
    pub fn incoming(&self) -> String {
        self.imap.display(993)
    }
    pub fn outgoing(&self) -> String {
        self.smtp.display(if self.starttls { 587 } else { 465 })
    }
    pub fn starttls(&self) -> bool {
        self.starttls
    }
}

#[derive(Clone, Default)]
pub struct Letter {
    pub remote: Option<RemoteId>,
    pub name: String,
    pub address: String,
    /// Primer destinatario: es lo que identifica un mensaje enviado.
    pub to_name: String,
    pub to_address: String,
    pub reply_to: String,
    pub subject: String,
    pub date: i64,
    pub preview: String,
    pub message_id: Option<String>,
    pub references: Vec<String>,
    pub excerpt: String,
    pub unread: bool,
    pub starred: bool,
    pub content: Option<Content>,
}

#[derive(Clone, Default)]
pub struct Content {
    pub text: String,
    /// Solo si el mensaje trae una versión HTML; `text` está siempre.
    pub html: Option<html::Html>,
    pub files: Vec<Attachment>,
    pub message_id: Option<String>,
}

#[derive(Clone)]
pub struct Attachment {
    pub name: String,
    pub data: Arc<[u8]>,
}

fn file_name(raw: &str) -> String {
    let name: String = raw
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or_default()
        .chars()
        .filter(|c| {
            !c.is_control() && !matches!(*c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        })
        .take(100)
        .collect();
    let name = name.trim().trim_start_matches('.');
    if name.is_empty() || name.len() > 240 {
        "adjunto.bin".into()
    } else {
        name.into()
    }
}

impl Attachment {
    pub fn load(path: &Path, used: usize) -> Result<Self> {
        const READ: &str = "No se pudo leer el archivo. Comprueba los permisos o elige otro.";
        // No esperar a que aparezca un escritor si el selector devuelve una FIFO.
        if !path.is_file() {
            return Err(READ);
        }
        let file = std::fs::File::open(path).map_err(|_| READ)?;
        if !file.metadata().map_err(|_| READ)?.is_file() {
            return Err(READ);
        }
        let left = MAX_FILE.saturating_sub(used);
        let mut data = Vec::new();
        file.take(left as u64 + 1)
            .read_to_end(&mut data)
            .map_err(|_| READ)?;
        if data.len() > left {
            return Err(TOO_BIG);
        }
        Ok(Self {
            name: file_name(&path.file_name().unwrap_or_default().to_string_lossy()),
            data: data.into(),
        })
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        options.mode(0o600);
        let mut f = options.open(path).map_err(|_| {
            "No se pudo crear el archivo. Elige una ruta libre con permiso de escritura."
        })?;
        f.write_all(&self.data)
            .and_then(|_| f.sync_all())
            .map_err(|_| {
                "El archivo puede estar incompleto. Comprueba el espacio y elige otro nombre."
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_before_using_secrets() {
        for host in [
            "smtp://example.org",
            "",
            "x\r\n",
            ".org",
            "x:0",
            "x:65536",
            "bad@host",
            "x/y",
            "-x.org",
        ] {
            assert!(
                Account::new(
                    "a@example.org",
                    "test".into(),
                    "imap.example.org",
                    host,
                    true
                )
                .is_err(),
                "{host:?}"
            );
        }
        assert!(Account::new("a@example.org", "p\r\n".into(), "a", "b", false).is_err());
    }

    #[test]
    fn attachments_are_private_bounded_and_do_not_overwrite() {
        let path = std::env::temp_dir().join(format!("archo-post-test-{}", std::process::id()));
        let file = Attachment {
            name: "data.bin".into(),
            data: Arc::from(&b"prueba"[..]),
        };
        file.save(&path).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(path.metadata().unwrap().permissions().mode() & 0o077, 0);
        }
        assert!(file.save(&path).is_err());
        assert_eq!(Attachment::load(&path, 0).unwrap().data, file.data);
        assert!(Attachment::load(&path, MAX_FILE).is_err());
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn no_paths_or_direction_overrides_from_mime() {
        assert_eq!(file_name("../a\\.demo\u{202e}.txt"), "demo.txt");
        assert_eq!(file_name(".."), "adjunto.bin");
    }
}
