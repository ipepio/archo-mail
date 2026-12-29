use super::thread::{clip_chars, normalize_id, MAX_MESSAGE_CHARS, MAX_REFERENCES};
use super::*;
mod folders;
#[cfg(test)]
mod tests;
use folders::{valid_path, Abilities};
pub use folders::{Filter, Folder, FolderKind, Folders, INBOX};
use html::Html;
use imap::types::{Fetch, Flag};
use mail_parser::{MessagePart, PartKind};
use native_tls::{TlsConnector, TlsStream};
use std::io;
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

const MAX_MESSAGE: u32 = 12 * 1024 * 1024;
const BUDGET: u64 = 16 * 1024 * 1024;
const PAGE: u32 = 50;
/// Los campos que se usan, por su nombre, y el principio del texto. Pedir los primeros bytes del
/// mensaje no vale: las firmas y saltos entre servidores pueden ocupar más que el remitente.
const HEAD: &str = "(UID FLAGS INTERNALDATE RFC822.SIZE BODY.PEEK[HEADER.FIELDS (FROM TO REPLY-TO \
SUBJECT DATE MESSAGE-ID REFERENCES IN-REPLY-TO MIME-VERSION CONTENT-TYPE \
CONTENT-TRANSFER-ENCODING)] BODY.PEEK[TEXT]<0.12288>)";
const MAX_FILES: usize = 32;
/// Archivos en total, con las imágenes que forman parte del texto.
const MAX_PARTS: usize = 256;
const REUSE: Duration = Duration::from_secs(90);
const NETWORK: &str =
    "No se pudo contactar con IMAP. Revisa la red y el servidor y vuelve a intentarlo.";
const PROTOCOL: &str =
    "No se pudo leer la respuesta de IMAP. Actualiza la bandeja para reintentar.";
const STALE: &str = "El buzón ha cambiado. Actualiza la bandeja antes de continuar.";
const SEARCH: &str =
    "El servidor no pudo hacer esta búsqueda. Prueba con otras palabras o vuelve a intentarlo.";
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

#[derive(Clone)]
struct Selected {
    mailbox: String,
    writable: bool,
    validity: u32,
}

pub(super) struct Live<S: Read + Write = TlsStream<TcpStream>> {
    session: imap::Session<Limited<S>>,
    budget: Arc<AtomicU64>,
    selected: Option<Selected>,
    abilities: Option<Abilities>,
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

/// Texto opaco para vistas que no comparten tipos con Rust.
impl std::fmt::Display for RemoteId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}.{}.{}", self.validity, self.uid, self.size)
    }
}

impl std::str::FromStr for RemoteId {
    type Err = &'static str;

    fn from_str(value: &str) -> Result<Self> {
        let mut parts = value.split('.').map(|part| part.parse().ok());
        match (parts.next(), parts.next(), parts.next(), parts.next()) {
            (Some(Some(validity)), Some(Some(uid)), Some(Some(size)), None) => {
                Ok(Self::new(validity, uid, size))
            }
            _ => Err(STALE),
        }
    }
}

/// El mensaje más antiguo ya entregado de una carpeta: desde ahí sigue la página siguiente.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Position {
    validity: u32,
    uid: u32,
    seq: u32,
}

impl std::fmt::Display for Position {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}.{}.{}", self.validity, self.uid, self.seq)
    }
}

impl std::str::FromStr for Position {
    type Err = &'static str;

    fn from_str(value: &str) -> Result<Self> {
        let id: RemoteId = value.parse()?;
        Ok(Self {
            validity: id.validity,
            uid: id.uid,
            seq: id.size,
        })
    }
}

/// Desde dónde se pide una página.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Start {
    #[default]
    Newest,
    /// Los siguientes más antiguos.
    After(Position),
    /// Otra vez los más nuevos, y el estado de los ya entregados hasta esa posición.
    Again(Position),
}

/// Estado actual de un mensaje que quien pide ya tenía.
pub struct Status {
    pub id: RemoteId,
    pub unread: bool,
    pub starred: bool,
}

#[derive(Default)]
pub struct Page {
    pub letters: Vec<Letter>,
    /// Solo con `Start::Again`: los anteriores a esta página que siguen en el servidor.
    pub kept: Vec<Status>,
    /// Mensajes de la carpeta o de la búsqueda completa, no solo de esta página.
    pub total: u32,
    pub position: Option<Position>,
    pub more: bool,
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
            abilities: None,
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

    pub fn folders(&self) -> Result<Folders> {
        self.perform(folders::folders)
    }

    /// Una página de la carpeta, de los mensajes más nuevos a los más antiguos.
    pub fn page(&self, mailbox: &str, filter: &Filter, start: Start) -> Result<Page> {
        check_mailbox(mailbox)?;
        self.perform(|live| page(live, mailbox, filter, start))
    }

    pub fn read(&self, mailbox: &str, id: RemoteId) -> Result<Letter> {
        check_mailbox(mailbox)?;
        if id.size > MAX_MESSAGE {
            return Err("Este mensaje supera los 12 MiB. Ábrelo en el correo de tu proveedor.");
        }
        self.perform(|live| read_message(live, mailbox, id))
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

    pub fn change(&self, mailbox: &str, id: RemoteId, change: Change) -> Result<()> {
        check_mailbox(mailbox)?;
        self.perform(|live| store(live, mailbox, id, change))
    }
}

fn check_mailbox(mailbox: &str) -> Result<()> {
    if valid_path(mailbox) {
        Ok(())
    } else {
        Err("Esa carpeta no está disponible. Actualiza la bandeja.")
    }
}

/// Abre la carpeta y devuelve su validez y cuántos mensajes tiene.
fn open<S: Read + Write>(
    live: &mut Live<S>,
    mailbox: &str,
    writable: bool,
    message: &'static str,
) -> std::result::Result<(Option<u32>, u32), Fault> {
    // Si falla, el servidor deja de tener carpeta abierta.
    live.selected = None;
    let opened = if writable {
        live.session.select(mailbox)
    } else {
        live.session.examine(mailbox)
    }
    .map_err(|err| fault(err, message))?;
    live.selected = opened.uid_validity.map(|validity| Selected {
        mailbox: mailbox.to_string(),
        writable,
        validity,
    });
    Ok((opened.uid_validity, opened.exists))
}

/// Deja abierta la carpeta del mensaje, sin repetir la orden si ya lo está.
fn enter<S: Read + Write>(
    live: &mut Live<S>,
    mailbox: &str,
    validity: u32,
    writable: bool,
    message: &'static str,
) -> std::result::Result<(), Fault> {
    let current = match &live.selected {
        Some(selected) if selected.mailbox == mailbox && (selected.writable || !writable) => {
            Some(selected.validity)
        }
        _ => None,
    };
    let current = match current {
        Some(current) => Some(current),
        None => open(live, mailbox, writable, message)?.0,
    };
    if current == Some(validity) {
        Ok(())
    } else {
        Err(Fault::Answer(STALE))
    }
}

fn abilities<S: Read + Write>(live: &mut Live<S>) -> std::result::Result<Abilities, Fault> {
    if let Some(known) = live.abilities {
        return Ok(known);
    }
    let found = live
        .session
        .capabilities()
        .map_err(|err| fault(err, PROTOCOL))?;
    let known = Abilities {
        gmail: found.has_str("X-GM-EXT-1"),
        literals: found.has_str("LITERAL+"),
    };
    live.abilities = Some(known);
    Ok(known)
}

fn page<S: Read + Write>(
    live: &mut Live<S>,
    mailbox: &str,
    filter: &Filter,
    start: Start,
) -> std::result::Result<Page, Fault> {
    let (validity, exists) = open(live, mailbox, false, PROTOCOL)?;
    if exists == 0 {
        return Ok(Page::default());
    }
    let validity = validity.ok_or(Fault::Answer(PROTOCOL))?;
    let (after, known) = match start {
        Start::Newest => (None, None),
        Start::After(position) if position.validity == validity => (Some(position), None),
        Start::After(_) => return Err(Fault::Answer(STALE)),
        // El servidor ha renumerado la carpeta: lo que se tenía ya no sirve y se empieza.
        Start::Again(position) => (None, Some(position).filter(|p| p.validity == validity)),
    };
    let known_abilities = if filter.searches() {
        abilities(live)?
    } else {
        Abilities::default()
    };
    match filter.criteria(known_abilities) {
        None => whole(live, validity, exists, after, known),
        Some(criteria) => matching(live, validity, &criteria, after, known),
    }
}

/// Carpeta entera, por número de orden: así no hay que pedir la lista de todos los mensajes.
/// Si se borra alguno entre dos páginas, los números bajan: puede repetirse un mensaje, que
/// aquí se descarta, pero nunca saltarse.
fn whole<S: Read + Write>(
    live: &mut Live<S>,
    validity: u32,
    exists: u32,
    after: Option<Position>,
    known: Option<Position>,
) -> std::result::Result<Page, Fault> {
    let mut top = after.map_or(exists, |p| p.seq.saturating_sub(1).min(exists));
    let mut page = Page {
        total: exists,
        position: after,
        ..Default::default()
    };
    while top > 0 && page.letters.is_empty() {
        let low = top.saturating_sub(PAGE - 1).max(1);
        let rows = live
            .session
            .fetch(format!("{low}:{top}"), HEAD)
            .map_err(|err| fault(err, PROTOCOL))?;
        let letters = parse_rows(&rows, validity)?;
        if letters.is_empty() {
            return Err(Fault::Answer(STALE));
        }
        page.letters = letters
            .into_iter()
            .filter(|letter| after.is_none_or(|p| uid_of(letter) < p.uid))
            .collect();
        let oldest = page.letters.iter().map(uid_of).min();
        page.position = Some(Position {
            validity,
            uid: oldest.or(after.map(|p| p.uid)).unwrap_or(1),
            seq: low,
        });
        top = low - 1;
    }
    page.more = top > 0;
    keep(live, &mut page, known, None)?;
    Ok(page)
}

/// Mensajes que cumplen un criterio, por identificador.
fn matching<S: Read + Write>(
    live: &mut Live<S>,
    validity: u32,
    criteria: &str,
    after: Option<Position>,
    known: Option<Position>,
) -> std::result::Result<Page, Fault> {
    let found = live
        .session
        .uid_search(criteria)
        .map_err(|err| fault(err, SEARCH))?;
    let mut uids: Vec<u32> = found.iter().copied().collect();
    uids.sort_unstable_by_key(|uid| std::cmp::Reverse(*uid));
    let mut page = Page {
        total: u32::try_from(uids.len()).unwrap_or(u32::MAX),
        position: after,
        ..Default::default()
    };
    if let Some(after) = after {
        uids.retain(|uid| *uid < after.uid);
    }
    page.more = uids.len() > PAGE as usize;
    uids.truncate(PAGE as usize);
    let Some(oldest) = uids.last().copied() else {
        return Ok(page);
    };
    let set = uids
        .iter()
        .map(u32::to_string)
        .collect::<Vec<_>>()
        .join(",");
    let rows = live
        .session
        .uid_fetch(set, HEAD)
        .map_err(|err| fault(err, PROTOCOL))?;
    page.letters = parse_rows(&rows, validity)?;
    page.position = Some(Position {
        validity,
        uid: oldest,
        seq: 1,
    });
    keep(live, &mut page, known, Some(&found))?;
    Ok(page)
}

/// Estado de los mensajes ya entregados que quedan por debajo de la página recién pedida.
fn keep<S: Read + Write>(
    live: &mut Live<S>,
    page: &mut Page,
    known: Option<Position>,
    matches: Option<&std::collections::HashSet<u32>>,
) -> std::result::Result<(), Fault> {
    let (Some(known), Some(first)) = (known, page.position) else {
        return Ok(());
    };
    if known.uid >= first.uid {
        return Ok(());
    }
    let rows = live
        .session
        .uid_fetch(
            format!("{}:{}", known.uid, first.uid - 1),
            "(UID FLAGS RFC822.SIZE)",
        )
        .map_err(|err| fault(err, PROTOCOL))?;
    let mut lowest = None;
    for row in rows.iter() {
        let (Some(uid), Some(size)) = (row.uid, row.size) else {
            continue;
        };
        if uid < known.uid || uid >= first.uid || matches.is_some_and(|set| !set.contains(&uid)) {
            continue;
        }
        lowest = Some(lowest.map_or(row.message, |seq: u32| seq.min(row.message)));
        page.kept.push(Status {
            id: RemoteId::new(first.validity, uid, size),
            unread: !row.flags().contains(&Flag::Seen),
            starred: row.flags().contains(&Flag::Flagged),
        });
    }
    if let Some(seq) = lowest {
        page.position = Some(Position { seq, ..known });
        page.more = match matches {
            Some(set) => set.iter().any(|uid| *uid < known.uid),
            None => seq > 1,
        };
    }
    Ok(())
}

fn uid_of(letter: &Letter) -> u32 {
    letter.remote.map_or(0, |id| id.uid)
}

/// Las filas sin cabecera son avisos de otros mensajes que el servidor puede intercalar.
fn parse_rows(
    rows: &imap::types::Fetches,
    validity: u32,
) -> std::result::Result<Vec<Letter>, Fault> {
    let mut letters = rows
        .iter()
        .filter(|row| row.header().is_some())
        .take(PAGE as usize)
        .map(|row| parse(row, validity, false).map_err(Fault::Answer))
        .collect::<std::result::Result<Vec<_>, Fault>>()?;
    letters.sort_by_key(|letter| std::cmp::Reverse(uid_of(letter)));
    Ok(letters)
}

fn read_message<S: Read + Write>(
    live: &mut Live<S>,
    mailbox: &str,
    id: RemoteId,
) -> std::result::Result<Letter, Fault> {
    enter(live, mailbox, id.validity, false, PROTOCOL)?;
    let rows = live
        .session
        .uid_fetch(
            id.uid.to_string(),
            "(UID FLAGS INTERNALDATE RFC822.SIZE BODY.PEEK[])",
        )
        .map_err(|err| fault(err, PROTOCOL))?;
    let row = rows
        .iter()
        .find(|row| row.uid == Some(id.uid))
        .ok_or(Fault::Answer(STALE))?;
    parse(row, id.validity, true).map_err(Fault::Answer)
}

fn store<S: Read + Write>(
    live: &mut Live<S>,
    mailbox: &str,
    id: RemoteId,
    change: Change,
) -> std::result::Result<(), Fault> {
    enter(live, mailbox, id.validity, true, CHANGE)?;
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
    let joined;
    let bytes = if full {
        let bytes = row.body().ok_or(PROTOCOL)?;
        if size > MAX_MESSAGE || bytes.len() != size as usize {
            return Err(PROTOCOL);
        }
        bytes
    } else {
        joined = [
            row.header().ok_or(PROTOCOL)?,
            row.text().unwrap_or_default(),
        ]
        .concat();
        &joined
    };
    let mut letter = Letter {
        remote: Some(RemoteId {
            validity,
            uid: row.uid.ok_or(PROTOCOL)?,
            size,
        }),
        unread: !row.flags().contains(&Flag::Seen),
        starred: row.flags().contains(&Flag::Flagged),
        // La llegada ordena la carpeta; la fecha del mensaje la escribe quien lo envía.
        date: row.internal_date().map_or(0, |date| date.timestamp()),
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
    if let Some(to) = msg.to().and_then(|v| v.first()) {
        letter.to_name = field(to.name().unwrap_or_default());
        letter.to_address = field(to.address().unwrap_or_default());
    }
    letter.reply_to = msg
        .reply_to()
        .and_then(|v| v.first())
        .and_then(|a| a.address())
        .map(field)
        .unwrap_or_default();
    letter.subject = field(msg.subject().unwrap_or_default());
    if letter.date == 0 {
        letter.date = msg.date().map_or(0, |d| d.to_timestamp());
    }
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
    letter.preview = msg
        .body_preview(1024)
        .unwrap_or_default()
        .chars()
        .filter(|c| !invisible(*c))
        .collect::<String>()
        .split_whitespace()
        .take(32)
        .map(short_link)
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
        let (files, html) = contents(&msg)?;
        let end = full_text.floor_char_boundary(MAX_BODY.min(full_text.len()));
        let mut text = full_text[..end].replace('\0', "").replace("\r\n", "\n");
        if end < full_text.len() {
            text.push_str("\n\n[Texto recortado por tamaño]");
        }
        letter.content = Some(Content {
            text,
            html,
            files,
            message_id: msg.message_id().map(field),
        });
    }
    Ok(letter)
}

/// Relleno que algunos boletines ponen para que la vista previa no siga con el texto.
fn invisible(c: char) -> bool {
    matches!(c, '\0' | '\u{ad}' | '\u{34f}' | '\u{61c}' | '\u{180e}' | '\u{200b}'..='\u{200f}'
        | '\u{2060}'..='\u{2064}' | '\u{feff}')
}

/// En la vista previa, de una dirección web basta el servidor: las de seguimiento la llenan.
fn short_link(word: &str) -> &str {
    let host = word
        .split_once("https://")
        .or_else(|| word.split_once("http://"))
        .map(|(_, rest)| rest.split(['/', '?', '#']).next().unwrap_or_default());
    host.filter(|host| !host.is_empty()).unwrap_or(word)
}

/// Archivos del mensaje y su versión HTML, si la tiene.
fn contents(msg: &mail_parser::Message<'_>) -> Result<(Vec<Attachment>, Option<Html>)> {
    const TOO_MANY: &str = "Más de 32 adjuntos. Abre el mensaje en el correo de tu proveedor.";
    let is_media = |part: &MessagePart<'_>| !part.is_text() && !part.is_multipart();
    let mut parts: Vec<MessagePart<'_>> = msg.attachments().collect();
    // Una foto entre dos textos es parte del cuerpo, no un adjunto: también hay que ofrecerla.
    for part in msg.html_body().chain(msg.text_body()).filter(is_media) {
        if !parts.iter().any(|known| known.id() == part.id()) {
            parts.push(part);
        }
    }
    if parts.len() > MAX_PARTS {
        return Err(TOO_MANY);
    }
    let html = msg
        .html_body()
        .any(|part| matches!(part.kind(), PartKind::Html))
        .then(|| {
            let texts: Vec<_> = msg.html_body().map(|part| part.text()).collect();
            let pieces: Vec<html::Part<'_>> = msg
                .html_body()
                .zip(&texts)
                .filter_map(|(part, text)| match (part.kind(), text) {
                    (PartKind::Html, Some(text)) => Some(html::Part::Html(text)),
                    (PartKind::Text, Some(text)) => Some(html::Part::Text(text)),
                    _ if part
                        .content_type()
                        .is_some_and(|t| t.ctype().eq_ignore_ascii_case("image")) =>
                    {
                        let index = parts.iter().position(|known| known.id() == part.id())?;
                        Some(html::Part::Image(index))
                    }
                    _ => None,
                })
                .collect();
            let ids: Vec<(String, usize)> = parts
                .iter()
                .enumerate()
                .filter_map(|(index, part)| {
                    let id = part.content_id()?.trim().trim_matches(['<', '>']);
                    Some((id.to_string(), index))
                })
                .collect();
            html::clean(&pieces, &ids)
        });
    let shown = html.as_ref().map_or(0, |html| html.images.len());
    if parts.len() - shown > MAX_FILES {
        return Err(TOO_MANY);
    }
    let files = parts
        .iter()
        .map(|part| Attachment {
            name: file_name(part.attachment_name().unwrap_or_default()),
            data: part.decoded().into_owned().into(),
        })
        .collect();
    Ok((files, html))
}
