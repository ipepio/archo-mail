use super::thread::{clip_chars, normalize_id, MAX_MESSAGE_CHARS, MAX_REFERENCES};
use super::*;
#[cfg(test)]
mod tests;
use imap::types::{Fetch, Flag};
use native_tls::{TlsConnector, TlsStream};
use std::io;
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

const MAX_MESSAGE: u32 = 12 * 1024 * 1024;
const BUDGET: u64 = 16 * 1024 * 1024;
const REUSE: Duration = Duration::from_secs(90);
const NETWORK: &str =
    "No se pudo contactar con IMAP. Revisa la red y el servidor y vuelve a intentarlo.";
const PROTOCOL: &str =
    "No se pudo leer la respuesta de IMAP. Actualiza la bandeja para reintentar.";
const STALE: &str = "El buzón ha cambiado. Actualiza la bandeja antes de continuar.";
const CHANGE: &str =
    "El servidor no confirmó el cambio. Actualiza la bandeja y comprueba los permisos.";

// El límite es para toda la operación, incluso si un servidor ignora el rango de FETCH.
struct Limited<T> {
    inner: T,
    budget: Arc<AtomicU64>,
}
impl<T: Read> Read for Limited<T> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        let left = self.budget.load(Ordering::Relaxed);
        if left == 0 {
            return Ok(0);
        }
        let max = left.min(buf.len() as u64) as usize;
        let read = self.inner.read(&mut buf[..max])?;
        self.budget.fetch_sub(read as u64, Ordering::Relaxed);
        Ok(read)
    }
}
impl<T: Write> Write for Limited<T> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.inner.write(buf)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}

#[derive(Clone, Copy)]
struct Selected {
    writable: bool,
    validity: u32,
}

pub(super) struct Live<S: Read + Write = TlsStream<TcpStream>> {
    session: imap::Session<Limited<S>>,
    budget: Arc<AtomicU64>,
    selected: Option<Selected>,
    used: SystemTime,
}

#[derive(Debug)]
enum Fault {
    Lost(&'static str),
    Answer(&'static str),
}

impl Fault {
    fn message(self) -> &'static str {
        match self {
            Fault::Lost(message) | Fault::Answer(message) => message,
        }
    }
}

fn fault(err: imap::Error, message: &'static str) -> Fault {
    match err {
        imap::Error::Io(_) | imap::Error::ConnectionLost | imap::Error::Bye(_) => {
            Fault::Lost(message)
        }
        _ => Fault::Answer(message),
    }
}

struct Xoauth2<'a> {
    email: &'a str,
    token: &'a str,
}

impl imap::Authenticator for Xoauth2<'_> {
    type Response = String;

    fn process(&self, challenge: &[u8]) -> Self::Response {
        // Un desafío no vacío es un error del servidor: se responde vacío para no reenviar el token.
        if challenge.is_empty() {
            format!("user={}\x01auth=Bearer {}\x01\x01", self.email, self.token)
        } else {
            String::new()
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct RemoteId {
    validity: u32,
    uid: u32,
    size: u32,
}

impl RemoteId {
    pub const fn new(validity: u32, uid: u32, size: u32) -> Self {
        Self {
            validity,
            uid,
            size,
        }
    }
}

#[derive(Clone, Copy)]
pub enum Change {
    Unread(bool),
    Starred(bool),
}

fn execute<T, S: Read + Write>(
    live: &mut Live<S>,
    op: impl Fn(&mut Live<S>) -> std::result::Result<T, Fault>,
) -> std::result::Result<T, Fault> {
    live.budget.store(BUDGET, Ordering::Relaxed);
    let result = op(live);
    if result.is_ok() {
        live.used = SystemTime::now();
        let _ = live.session.take_all_unsolicited();
    }
    result
}

fn fresh<S: Read + Write>(live: &Live<S>) -> bool {
    SystemTime::now()
        .duration_since(live.used)
        .map(|elapsed| elapsed < REUSE)
        .unwrap_or(false)
}

impl Account {
    fn login(&self) -> Result<Live> {
        let secret = self.secret()?;
        let mut addresses = (self.imap.host.as_str(), self.imap.port)
            .to_socket_addrs()
            .map_err(|_| NETWORK)?;
        let tcp = addresses
            .by_ref()
            .take(4)
            .find_map(|addr| TcpStream::connect_timeout(&addr, TIMEOUT).ok())
            .ok_or(NETWORK)?;
        tcp.set_read_timeout(Some(TIMEOUT)).map_err(|_| NETWORK)?;
        tcp.set_write_timeout(Some(TIMEOUT)).map_err(|_| NETWORK)?;
        let mut builder = TlsConnector::builder();
        builder.min_protocol_version(Some(native_tls::Protocol::Tlsv12));
        if let Some(pem) = &self.bridge_cert {
            let cert = native_tls::Certificate::from_pem(pem).map_err(|_| NETWORK)?;
            builder.add_root_certificate(cert);
        }
        let tls = builder
            .build()
            .map_err(|_| NETWORK)?
            .connect(&self.imap.host, tcp)
            .map_err(|_| "No se pudo verificar la conexión segura. Comprueba el nombre del servidor IMAP y su certificado.")?;
        let budget = Arc::new(AtomicU64::new(BUDGET));
        let mut client = imap::Client::new(Limited {
            inner: tls,
            budget: Arc::clone(&budget),
        });
        client.read_greeting().map_err(|_| PROTOCOL)?;
        let session = if self.oauth {
            let auth = Xoauth2 {
                email: &self.email,
                token: &secret,
            };
            client.authenticate("XOAUTH2", &auth).map_err(|(err, _)| match err {
                imap::Error::No(_) => "IMAP rechazó el acceso XOAUTH2. Revisa el token de acceso OAuth2 de la cuenta.",
                _ => PROTOCOL,
            })?
        } else {
            client.login(&self.email, &secret).map_err(|(err, _)| match err {
                imap::Error::No(_) => "IMAP rechazó el acceso. Comprueba la dirección, la contraseña de aplicación y el permiso IMAP.",
                _ => PROTOCOL,
            })?
        };
        Ok(Live {
            session,
            budget,
            selected: None,
            used: SystemTime::now(),
        })
    }

    fn take_fresh(&self) -> Option<Live> {
        let taken = {
            let mut slot = match self.live.lock() {
                Ok(guard) => guard,
                Err(poisoned) => poisoned.into_inner(),
            };
            slot.take()
        };
        match taken {
            Some(live) if fresh(&live) => Some(live),
            // Una sesión caducada se descarta sin un LOGOUT que pueda bloquear.
            _ => None,
        }
    }

    fn put(&self, live: Live) {
        let extra = {
            let mut slot = match self.live.lock() {
                Ok(guard) => guard,
                Err(poisoned) => poisoned.into_inner(),
            };
            if slot.is_some() {
                Some(live)
            } else {
                *slot = Some(live);
                None
            }
        };
        if let Some(mut extra) = extra {
            let _ = extra.session.logout();
        }
    }

    fn perform<T>(&self, op: impl Fn(&mut Live) -> std::result::Result<T, Fault>) -> Result<T> {
        if let Some(mut live) = self.take_fresh() {
            match execute(&mut live, &op) {
                Ok(value) => {
                    self.put(live);
                    return Ok(value);
                }
                // Una respuesta negativa o ilegible no se repite.
                Err(Fault::Answer(message)) => return Err(message),
                // La sesión reutilizada se cayó: se descarta y se prueba una sola vez más.
                Err(Fault::Lost(_)) => {}
            }
        }
        let mut live = self.login()?;
        match execute(&mut live, &op) {
            Ok(value) => {
                self.put(live);
                Ok(value)
            }
            Err(fault) => Err(fault.message()),
        }
    }

    pub fn inbox(&self) -> Result<Vec<Letter>> {
        self.perform(snapshot)
    }

    pub fn read(&self, id: RemoteId) -> Result<Letter> {
        if id.size > MAX_MESSAGE {
            return Err("Este mensaje supera los 12 MiB. Ábrelo en el correo de tu proveedor.");
        }
        self.perform(|live| read_message(live, id))
    }

    /// Cierra la conexión IMAP conservada, si la hay. Bloqueante, como el resto.
    pub fn release(&self) {
        let live = {
            let mut slot = match self.live.lock() {
                Ok(guard) => guard,
                Err(poisoned) => poisoned.into_inner(),
            };
            slot.take()
        };
        if let Some(mut live) = live {
            let _ = live.session.logout();
        }
    }

    pub fn change(&self, id: RemoteId, change: Change) -> Result<()> {
        self.perform(|live| store(live, id, change))
    }
}

fn snapshot<S: Read + Write>(live: &mut Live<S>) -> std::result::Result<Vec<Letter>, Fault> {
    let mailbox = live
        .session
        .examine("INBOX")
        .map_err(|err| fault(err, PROTOCOL))?;
    let validity = mailbox.uid_validity;
    live.selected = validity.map(|validity| Selected {
        writable: false,
        validity,
    });
    if mailbox.exists == 0 {
        return Ok(Vec::new());
    }
    let validity = validity.ok_or(Fault::Answer(PROTOCOL))?;
    let range = format!("{}:*", mailbox.exists.saturating_sub(49).max(1));
    let rows = live
        .session
        .fetch(range, "(UID FLAGS RFC822.SIZE BODY.PEEK[]<0.8192>)")
        .map_err(|err| fault(err, PROTOCOL))?;
    let mut letters = rows
        .iter()
        .filter(|row| row.body().is_some())
        .take(50)
        .map(|row| parse(row, validity, false).map_err(Fault::Answer))
        .collect::<std::result::Result<Vec<_>, Fault>>()?;
    if letters.is_empty() {
        return Err(Fault::Answer(STALE));
    }
    letters.sort_by_key(|letter| std::cmp::Reverse(letter.remote.map(|id| id.uid)));
    Ok(letters)
}

fn read_message<S: Read + Write>(
    live: &mut Live<S>,
    id: RemoteId,
) -> std::result::Result<Letter, Fault> {
    if live.selected.map(|selected| selected.validity) != Some(id.validity) {
        let mailbox = live
            .session
            .examine("INBOX")
            .map_err(|err| fault(err, PROTOCOL))?;
        let validity = mailbox.uid_validity;
        live.selected = validity.map(|validity| Selected {
            writable: false,
            validity,
        });
        if validity != Some(id.validity) {
            return Err(Fault::Answer(STALE));
        }
    }
    let rows = live
        .session
        .uid_fetch(id.uid.to_string(), "(UID FLAGS RFC822.SIZE BODY.PEEK[])")
        .map_err(|err| fault(err, PROTOCOL))?;
    let row = rows
        .iter()
        .find(|row| row.uid == Some(id.uid))
        .ok_or(Fault::Answer(STALE))?;
    parse(row, id.validity, true).map_err(Fault::Answer)
}

fn store<S: Read + Write>(
    live: &mut Live<S>,
    id: RemoteId,
    change: Change,
) -> std::result::Result<(), Fault> {
    let select = match live.selected {
        Some(Selected {
            writable: true,
            validity,
        }) => {
            if validity != id.validity {
                return Err(Fault::Answer(STALE));
            }
            false
        }
        _ => true,
    };
    if select {
        let mailbox = live
            .session
            .select("INBOX")
            .map_err(|err| fault(err, CHANGE))?;
        let validity = mailbox.uid_validity;
        live.selected = validity.map(|validity| Selected {
            writable: true,
            validity,
        });
        if validity != Some(id.validity) {
            return Err(Fault::Answer(STALE));
        }
    }
    let (flag, set, name) = match change {
        Change::Unread(unread) => (Flag::Seen, !unread, "\\Seen"),
        Change::Starred(starred) => (Flag::Flagged, starred, "\\Flagged"),
    };
    let op = if set { '+' } else { '-' };
    live.session
        .uid_store(id.uid.to_string(), format!("{op}FLAGS.SILENT ({name})"))
        .map_err(|err| fault(err, CHANGE))?;
    let rows = live
        .session
        .uid_fetch(id.uid.to_string(), "(UID FLAGS)")
        .map_err(|err| fault(err, CHANGE))?;
    let row = rows
        .iter()
        .find(|row| row.uid == Some(id.uid))
        .ok_or(Fault::Answer(STALE))?;
    if row.flags().contains(&flag) == set {
        Ok(())
    } else {
        Err(Fault::Answer(CHANGE))
    }
}

fn field(s: &str) -> String {
    s.chars()
        .filter(|c| {
            !c.is_control() && !matches!(*c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        })
        .take(998)
        .collect()
}

fn parse(row: &Fetch<'_>, validity: u32, full: bool) -> Result<Letter> {
    let size = row.size.ok_or(PROTOCOL)?;
    let bytes = row.body().ok_or(PROTOCOL)?;
    if full && (size > MAX_MESSAGE || bytes.len() != size as usize) {
        return Err(PROTOCOL);
    }
    let mut letter = Letter {
        remote: Some(RemoteId {
            validity,
            uid: row.uid.ok_or(PROTOCOL)?,
            size,
        }),
        unread: !row.flags().contains(&Flag::Seen),
        starred: row.flags().contains(&Flag::Flagged),
        ..Default::default()
    };
    // Un encabezado truncado no impide abrir el resto del buzón.
    let Some(msg) = mail_parser::MessageParser::default().parse(bytes) else {
        if full {
            return Err("Mensaje ilegible. Ábrelo en el correo de tu proveedor.");
        }
        return Ok(letter);
    };
    if let Some(from) = msg.from().and_then(|v| v.first()) {
        letter.name = field(from.name().unwrap_or_default());
        letter.address = field(from.address().unwrap_or_default());
    }
    letter.reply_to = msg
        .reply_to()
        .and_then(|v| v.first())
        .and_then(|a| a.address())
        .map(field)
        .unwrap_or_default();
    letter.subject = field(msg.subject().unwrap_or_default());
    letter.date = msg.date().map_or(0, |d| d.to_timestamp());
    letter.message_id = msg.message_id().and_then(normalize_id);
    let mut references = Vec::new();
    if let Some(list) = msg.references() {
        for raw in list.iter().skip(list.len().saturating_sub(MAX_REFERENCES)) {
            if let Some(id) = normalize_id(raw) {
                if !references.contains(&id) {
                    references.push(id);
                }
            }
        }
    }
    if let Some(list) = msg.in_reply_to() {
        for raw in list.iter().take(1) {
            if let Some(id) = normalize_id(raw) {
                references.retain(|r| r != &id);
                references.push(id);
            }
        }
    }
    let extra = references.len().saturating_sub(MAX_REFERENCES);
    if extra > 0 {
        references.drain(..extra);
    }
    letter.references = references;
    let preview = msg.body_preview(512).unwrap_or_default().replace('\0', "");
    letter.preview = preview
        .split_whitespace()
        .take(32)
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(160)
        .collect();
    let full_text = msg.body_text(0).unwrap_or_default();
    letter.excerpt = clip_chars(
        &full_text.replace('\0', "").replace("\r\n", "\n"),
        MAX_MESSAGE_CHARS,
    );
    if full {
        let mut files = Vec::new();
        if msg.attachments().len() > 32 {
            return Err("Más de 32 adjuntos. Abre el mensaje en el correo de tu proveedor.");
        }
        for part in msg.attachments() {
            files.push(Attachment {
                name: file_name(part.attachment_name().unwrap_or_default()),
                data: part.decoded().into_owned().into(),
            });
        }
        let end = full_text.floor_char_boundary(MAX_BODY.min(full_text.len()));
        let mut text = full_text[..end].replace('\0', "").replace("\r\n", "\n");
        if end < full_text.len() {
            text.push_str("\n\n[Texto recortado por tamaño]");
        }
        letter.content = Some(Content {
            text,
            files,
            message_id: msg.message_id().map(field),
        });
    }
    Ok(letter)
}
