//! Correo: comandos de la vista sobre archo-post, caché de cuerpos y adjuntos en memoria.
use archo_post::html::{Html, Link};
use archo_post::{
    oauth, vault, Account, Attachment, Change, Content, Filter, FolderKind, Letter as CoreLetter,
    RemoteId, Start,
};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tauri::{AppHandle, Manager, Runtime, State, Window, WindowEvent};
use tauri_plugin_dialog::{DialogExt, FileDialogBuilder, MessageDialogButtons, MessageDialogKind};
use tauri_plugin_opener::OpenerExt;

const MAX_BODIES: usize = 12;
const MAX_CACHE_BYTES: usize = 24 * 1024 * 1024;
const MAX_FILES: usize = 32;
const MAX_LINK_BYTES: usize = 4096;
const RELEASE_AFTER: Duration = Duration::from_secs(60);

const SIGN_IN: &str = "Vuelve a entrar en esta cuenta.";
const DRAFT_FILE_MISSING: &str =
    "Algún adjunto del borrador ya no está disponible. Quítalo o vuelve a elegirlo.";
const KEEP_FILE_MISSING: &str =
    "Algún adjunto recibido ya no está disponible. Abre de nuevo el mensaje.";
const SAVE_FILE_MISSING: &str =
    "El adjunto ya no está disponible. Abre de nuevo el mensaje o vuelve a elegirlo.";
const BAD_LINK: &str = "El enlace no es válido. Solo se pueden abrir direcciones web http o https.";
const BAD_PLACE: &str = "El mensaje ya no está disponible. Actualiza la bandeja.";
pub const OPEN_FAILED: &str = "No se pudo abrir el enlace.";
const SAVE_FAILED: &str =
    "No se pudo guardar el archivo. Elige otra ruta con permiso de escritura.";
const READ_PATH_FAILED: &str = "No se pudo leer el archivo. Comprueba los permisos o elige otro.";
const TOO_MANY_FILES: &str = "Máximo 32 archivos por borrador.";

static NEXT_RECEIVED: AtomicU64 = AtomicU64::new(1);
static NEXT_PAGE: AtomicU64 = AtomicU64::new(1);
static NEXT_DRAFT: AtomicU64 = AtomicU64::new(1);
static NEXT_TEMP: AtomicU64 = AtomicU64::new(1);

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Trouble {
    pub message: String,
    pub sign_in: bool,
}

impl Trouble {
    fn new(message: impl Into<String>) -> Self {
        let message = message.into();
        Self {
            sign_in: message == oauth::SIGN_IN_AGAIN,
            message,
        }
    }

    fn sign_in_again() -> Self {
        Self {
            message: SIGN_IN.into(),
            sign_in: true,
        }
    }
}

impl From<String> for Trouble {
    fn from(message: String) -> Self {
        Self::new(message)
    }
}

fn trouble(message: &str) -> Trouble {
    Trouble::new(message)
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Letter {
    pub id: String,
    pub name: String,
    pub address: String,
    pub to_name: String,
    pub to_address: String,
    pub reply_to: String,
    pub subject: String,
    pub date: i64,
    pub preview: String,
    pub unread: bool,
    pub starred: bool,
}

/// Dónde está un mensaje. El identificador del servidor solo vale dentro de su carpeta,
/// así que la vista recibe los dos juntos en un texto opaco.
struct Place {
    id: RemoteId,
    mailbox: String,
}

impl Place {
    fn text(id: RemoteId, mailbox: &str) -> String {
        format!("{id}/{mailbox}")
    }

    fn parse(value: &str) -> Result<Self, Trouble> {
        let (id, mailbox) = value
            .split_once('/')
            .ok_or_else(|| Trouble::new(BAD_PLACE))?;
        Ok(Self {
            id: id.parse().map_err(trouble)?,
            mailbox: mailbox.into(),
        })
    }
}

#[derive(Debug, Serialize)]
pub struct Folder {
    pub path: String,
    pub name: String,
    pub kind: &'static str,
}

#[derive(Debug, Serialize)]
pub struct Folders {
    pub list: Vec<Folder>,
    pub unread: Option<u32>,
}

/// Qué se quiere ver. `after` sigue desde una posición; `again` refresca hasta ella.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Query {
    pub mailbox: String,
    #[serde(default)]
    pub unread: bool,
    #[serde(default)]
    pub starred: bool,
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub after: Option<String>,
    #[serde(default)]
    pub again: Option<String>,
}

impl Query {
    fn start(&self) -> Result<Start, Trouble> {
        Ok(match (&self.after, &self.again) {
            (Some(position), _) => Start::After(position.parse().map_err(trouble)?),
            (None, Some(position)) => Start::Again(position.parse().map_err(trouble)?),
            (None, None) => Start::Newest,
        })
    }
}

#[derive(Debug, Serialize)]
pub struct Kept {
    pub id: String,
    pub unread: bool,
    pub starred: bool,
}

#[derive(Debug, Serialize)]
pub struct Page {
    pub letters: Vec<Letter>,
    pub kept: Vec<Kept>,
    pub total: u32,
    pub position: Option<String>,
    pub more: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FileInfo {
    pub token: String,
    pub name: String,
    pub size: usize,
}

/// Versión HTML de un mensaje: se ve en un marco con esa dirección, no llega a la vista.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Frame {
    pub url: String,
    /// Tiene imágenes en otros servidores, que no se piden salvo que se indique.
    pub remote: bool,
    /// Archivos que ya se ven dentro del mensaje.
    pub embedded: Vec<String>,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct Body {
    pub text: String,
    pub files: Vec<FileInfo>,
    pub html: Option<Frame>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Outgoing {
    pub to: String,
    pub subject: String,
    pub text: String,
    pub files: Vec<String>,
    #[serde(default)]
    pub in_reply_to: Option<String>,
}

#[derive(Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Unread {
    pub unread: bool,
}

#[derive(Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Starred {
    pub starred: bool,
}

#[derive(Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(untagged)]
pub enum Mark {
    Unread(Unread),
    Starred(Starred),
}

impl Mark {
    fn change(&self) -> Change {
        match self {
            Mark::Unread(value) => Change::Unread(value.unread),
            Mark::Starred(value) => Change::Starred(value.starred),
        }
    }
}

#[derive(Default)]
struct Cache {
    order: VecDeque<String>,
    bodies: HashMap<String, Cached>,
    bytes: usize,
}

struct Cached {
    text: String,
    /// Con el número que lleva en su dirección.
    html: Option<(u64, Arc<Html>)>,
    embedded: Vec<String>,
    message_id: Option<String>,
    files: Vec<FileInfo>,
    size: usize,
}

impl Cached {
    fn body(&self) -> Body {
        Body {
            text: self.text.clone(),
            files: self.files.clone(),
            html: self.html.as_ref().map(|(page, html)| Frame {
                url: crate::message::address(*page),
                remote: html.remote,
                embedded: self.embedded.clone(),
            }),
        }
    }
}

impl Cache {
    fn touch(&mut self, id: &str) {
        self.order.retain(|known| known != id);
        self.order.push_back(id.to_string());
    }

    fn remove(&mut self, id: &str) -> Option<Cached> {
        let body = self.bodies.remove(id)?;
        self.order.retain(|known| known != id);
        self.bytes = self.bytes.saturating_sub(body.size);
        Some(body)
    }
}

#[derive(Default)]
struct Store {
    caches: HashMap<String, Cache>,
    received: HashMap<String, Attachment>,
    drafts: HashMap<String, Attachment>,
}

impl Store {
    fn lookup(&mut self, key: &str, id: &str) -> Option<Body> {
        let cache = self.caches.get_mut(key)?;
        if !cache.bodies.contains_key(id) {
            return None;
        }
        let result = cache.bodies.get(id)?.body();
        cache.touch(id);
        Some(result)
    }

    fn page(&self, page: u64) -> Option<(&Cached, &Arc<Html>)> {
        self.caches
            .values()
            .flat_map(|cache| cache.bodies.values())
            .find_map(|cached| match &cached.html {
                Some((known, html)) if *known == page => Some((cached, html)),
                _ => None,
            })
    }

    fn cached_message_id(&mut self, key: &str, id: &str) -> Option<Option<String>> {
        let cache = self.caches.get_mut(key)?;
        let value = cache.bodies.get(id)?.message_id.clone();
        cache.touch(id);
        Some(value)
    }

    fn put_body(&mut self, key: &str, id: String, content: Content) -> Result<Body, Trouble> {
        let Content {
            text,
            html,
            files: attachments,
            message_id,
        } = content;
        let size = text.len()
            + html.as_ref().map_or(0, Html::size)
            + attachments.iter().map(|a| a.data.len()).sum::<usize>();
        if size > MAX_CACHE_BYTES {
            return Err(Trouble::new(
                "El mensaje es demasiado grande. Ábrelo en el correo de tu proveedor.",
            ));
        }
        let mut cache = self.caches.remove(key).unwrap_or_default();
        let mut evicted = Vec::new();
        if let Some(old) = cache.remove(&id) {
            evicted.extend(old.files.into_iter().map(|f| f.token));
        }
        while cache.order.len() >= MAX_BODIES || cache.bytes + size > MAX_CACHE_BYTES {
            let Some(oldest) = cache.order.front().cloned() else {
                break;
            };
            if let Some(old) = cache.remove(&oldest) {
                evicted.extend(old.files.into_iter().map(|f| f.token));
            }
        }
        for token in evicted {
            self.received.remove(&token);
        }
        let mut files = Vec::with_capacity(attachments.len());
        let mut embedded = Vec::new();
        for (index, attachment) in attachments.into_iter().enumerate() {
            let token = next_token('r', &NEXT_RECEIVED);
            // Una imagen en un formato que no se enseña sigue en la lista de adjuntos.
            let seen = html.as_ref().is_some_and(|h| h.images.contains(&index));
            if seen && crate::message::image_type(&attachment.data).is_some() {
                embedded.push(token.clone());
            }
            let file = FileInfo {
                token: token.clone(),
                name: attachment.name.clone(),
                size: attachment.data.len(),
            };
            self.received.insert(token, attachment);
            files.push(file);
        }
        let cached = Cached {
            text,
            html: html.map(|html| {
                let page = NEXT_PAGE.fetch_add(1, Ordering::Relaxed);
                (page, Arc::new(html))
            }),
            embedded,
            message_id,
            files,
            size,
        };
        let result = cached.body();
        cache.bodies.insert(id.clone(), cached);
        cache.order.push_back(id);
        cache.bytes += size;
        self.caches.insert(key.to_string(), cache);
        Ok(result)
    }

    fn forget_account(&mut self, key: &str) {
        if let Some(cache) = self.caches.remove(key) {
            for body in cache.bodies.values() {
                for file in &body.files {
                    self.received.remove(&file.token);
                }
            }
        }
    }

    fn held_usage(&self, held: &[String]) -> Result<(usize, usize), Trouble> {
        let mut bytes = 0usize;
        for token in held {
            if !token.starts_with('c') {
                return Err(Trouble::new(DRAFT_FILE_MISSING));
            }
            let attachment = self
                .drafts
                .get(token)
                .ok_or_else(|| Trouble::new(DRAFT_FILE_MISSING))?;
            bytes = bytes.saturating_add(attachment.data.len());
        }
        Ok((held.len(), bytes))
    }

    fn add_drafts(&mut self, attachments: Vec<Attachment>) -> Vec<FileInfo> {
        let mut files = Vec::with_capacity(attachments.len());
        for attachment in attachments {
            let token = next_token('c', &NEXT_DRAFT);
            let file = FileInfo {
                token: token.clone(),
                name: attachment.name.clone(),
                size: attachment.data.len(),
            };
            self.drafts.insert(token, attachment);
            files.push(file);
        }
        files
    }

    fn keep(&mut self, tokens: &[String]) -> Result<Vec<FileInfo>, Trouble> {
        let mut attachments = Vec::with_capacity(tokens.len());
        for token in tokens {
            if !token.starts_with('r') {
                return Err(Trouble::new(KEEP_FILE_MISSING));
            }
            let attachment = self
                .received
                .get(token)
                .cloned()
                .ok_or_else(|| Trouble::new(KEEP_FILE_MISSING))?;
            attachments.push(attachment);
        }
        Ok(self.add_drafts(attachments))
    }

    fn drop_drafts(&mut self, tokens: &[String]) {
        for token in tokens {
            if token.starts_with('c') {
                self.drafts.remove(token);
            }
        }
    }

    fn resolve_drafts(&self, tokens: &[String]) -> Result<Vec<Attachment>, Trouble> {
        let mut attachments = Vec::with_capacity(tokens.len());
        for token in tokens {
            if !token.starts_with('c') {
                return Err(Trouble::new(DRAFT_FILE_MISSING));
            }
            let attachment = self
                .drafts
                .get(token)
                .cloned()
                .ok_or_else(|| Trouble::new(DRAFT_FILE_MISSING))?;
            attachments.push(attachment);
        }
        Ok(attachments)
    }

    fn consume_drafts(&mut self, tokens: &[String]) {
        for token in tokens {
            if token.starts_with('c') {
                self.drafts.remove(token);
            }
        }
    }

    fn attachment(&self, token: &str) -> Result<Attachment, Trouble> {
        let found = if token.starts_with('r') {
            self.received.get(token)
        } else if token.starts_with('c') {
            self.drafts.get(token)
        } else {
            None
        };
        found
            .cloned()
            .ok_or_else(|| Trouble::new(SAVE_FILE_MISSING))
    }
}

fn next_token(prefix: char, counter: &AtomicU64) -> String {
    format!("{prefix}{}", counter.fetch_add(1, Ordering::Relaxed))
}

pub struct Mail {
    store: Mutex<Store>,
    saved: Mutex<HashMap<String, String>>,
    generations: Arc<Mutex<HashMap<String, u64>>>,
    unsaved: AtomicBool,
    closing: AtomicBool,
}

impl Default for Mail {
    fn default() -> Self {
        Self {
            store: Mutex::new(Store::default()),
            saved: Mutex::new(HashMap::new()),
            generations: Arc::new(Mutex::new(HashMap::new())),
            unsaved: AtomicBool::new(false),
            closing: AtomicBool::new(false),
        }
    }
}

impl Mail {
    pub fn note_saved(&self, email: &str, token: &str) {
        crate::lock(&self.saved).insert(email.to_lowercase(), token.to_string());
    }

    /// Borra la clave con el cerrojo de los guardados: una renovación en curso no la repone.
    pub fn forget_secret<E>(
        &self,
        email: &str,
        remove: impl FnOnce() -> Result<(), E>,
    ) -> Result<(), E> {
        let mut saved = crate::lock(&self.saved);
        remove()?;
        saved.remove(&email.to_lowercase());
        Ok(())
    }

    pub fn forget_account(&self, email: &str) {
        let key = email.to_lowercase();
        crate::lock(&self.store).forget_account(&key);
        let mut generations = crate::lock(&self.generations);
        let slot = generations.entry(key).or_insert(0);
        *slot = slot.wrapping_add(1);
    }

    pub fn set_unsaved(&self, value: bool) {
        self.unsaved.store(value, Ordering::Relaxed);
    }

    fn has_unsaved(&self) -> bool {
        self.unsaved.load(Ordering::Relaxed)
    }

    fn claim_close_dialog(&self) -> bool {
        !self.closing.swap(true, Ordering::AcqRel)
    }

    fn release_close_dialog(&self) {
        self.closing.store(false, Ordering::Release);
    }

    fn lookup(&self, key: &str, id: &str) -> Option<Body> {
        crate::lock(&self.store).lookup(key, id)
    }

    fn cached_message_id(&self, key: &str, id: &str) -> Option<Option<String>> {
        crate::lock(&self.store).cached_message_id(key, id)
    }

    fn store_letter(&self, key: &str, id: String, letter: CoreLetter) -> Result<Body, Trouble> {
        let mut content = letter.content.unwrap_or_default();
        content.message_id = content.message_id.or(letter.message_id);
        crate::lock(&self.store).put_body(key, id, content)
    }

    #[cfg(test)]
    pub fn keep_for_test(&self, key: &str, id: &str, content: Content) -> Body {
        let mut store = crate::lock(&self.store);
        store.put_body(key, id.into(), content).unwrap()
    }

    pub fn html(&self, page: u64) -> Option<Arc<Html>> {
        let store = crate::lock(&self.store);
        store.page(page).map(|(_, html)| Arc::clone(html))
    }

    pub fn html_link(&self, page: u64, index: usize) -> Option<Link> {
        self.html(page)?.links.get(index).cloned()
    }

    /// Solo las imágenes que ese mensaje enseña, no cualquiera de sus archivos.
    pub fn html_image(&self, page: u64, index: usize) -> Option<Arc<[u8]>> {
        let store = crate::lock(&self.store);
        let (cached, html) = store.page(page)?;
        if !html.images.contains(&index) {
            return None;
        }
        let token = &cached.files.get(index)?.token;
        Some(Arc::clone(&store.received.get(token)?.data))
    }

    fn held_usage(&self, held: &[String]) -> Result<(usize, usize), Trouble> {
        crate::lock(&self.store).held_usage(held)
    }

    fn add_drafts(&self, attachments: Vec<Attachment>) -> Vec<FileInfo> {
        crate::lock(&self.store).add_drafts(attachments)
    }

    fn keep(&self, tokens: &[String]) -> Result<Vec<FileInfo>, Trouble> {
        crate::lock(&self.store).keep(tokens)
    }

    fn drop_drafts(&self, tokens: &[String]) {
        crate::lock(&self.store).drop_drafts(tokens);
    }

    fn resolve_drafts(&self, tokens: &[String]) -> Result<Vec<Attachment>, Trouble> {
        crate::lock(&self.store).resolve_drafts(tokens)
    }

    fn consume_drafts(&self, tokens: &[String]) {
        crate::lock(&self.store).consume_drafts(tokens);
    }

    fn attachment(&self, token: &str) -> Result<Attachment, Trouble> {
        crate::lock(&self.store).attachment(token)
    }

    fn after_network(&self, key: &str, account: &Arc<Account>) {
        if let Some(token) = account.refresh_token() {
            if let Some(last) = crate::lock(&self.saved).get_mut(key) {
                if *last != token && vault::save(account.email(), &token).is_ok() {
                    *last = token;
                }
            }
        }
        let generation = {
            let mut generations = crate::lock(&self.generations);
            let slot = generations.entry(key.to_string()).or_insert(0);
            *slot = slot.wrapping_add(1);
            *slot
        };
        let generations = Arc::clone(&self.generations);
        let key = key.to_string();
        let account = Arc::clone(account);
        std::thread::spawn(move || {
            std::thread::sleep(RELEASE_AFTER);
            let current = crate::lock(&generations).get(&key).copied();
            if current == Some(generation) {
                account.release();
            }
        });
    }
}

fn account_key(email: &str) -> String {
    email.to_lowercase()
}

fn resolve_account(shared: &crate::Shared, email: &str) -> Result<(String, Arc<Account>), Trouble> {
    let key = account_key(email);
    let account = crate::lock(&shared.live)
        .get(&key)
        .cloned()
        .ok_or_else(Trouble::sign_in_again)?;
    Ok((key, account))
}

fn folder_kind(kind: FolderKind) -> &'static str {
    match kind {
        FolderKind::Inbox => "inbox",
        FolderKind::All => "all",
        FolderKind::Archive => "archive",
        FolderKind::Starred => "starred",
        FolderKind::Important => "important",
        FolderKind::Sent => "sent",
        FolderKind::Drafts => "drafts",
        FolderKind::Spam => "spam",
        FolderKind::Trash => "trash",
        FolderKind::Other => "other",
    }
}

fn shown(letter: CoreLetter, mailbox: &str) -> Option<Letter> {
    Some(Letter {
        id: Place::text(letter.remote?, mailbox),
        name: letter.name,
        address: letter.address,
        to_name: letter.to_name,
        to_address: letter.to_address,
        reply_to: letter.reply_to,
        subject: letter.subject,
        date: letter.date,
        preview: letter.preview,
        unread: letter.unread,
        starred: letter.starred,
    })
}

pub fn validate_link(raw: &str) -> Result<tauri::Url, Trouble> {
    if raw.len() > MAX_LINK_BYTES || raw.chars().any(char::is_control) {
        return Err(Trouble::new(BAD_LINK));
    }
    let url = tauri::Url::parse(raw).map_err(|_| Trouble::new(BAD_LINK))?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err(Trouble::new(BAD_LINK));
    }
    if url.host_str().is_none_or(str::is_empty)
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return Err(Trouble::new(BAD_LINK));
    }
    Ok(url)
}

fn draft(message: &Outgoing, files: Vec<Attachment>, message_id: Option<String>) -> CoreLetter {
    CoreLetter {
        address: message.to.clone(),
        subject: message.subject.clone(),
        content: Some(Content {
            text: message.text.clone(),
            files,
            message_id,
            ..Default::default()
        }),
        ..Default::default()
    }
}

fn message_id(letter: &CoreLetter) -> Option<String> {
    letter
        .content
        .as_ref()
        .and_then(|content| content.message_id.clone())
        .or_else(|| letter.message_id.clone())
}

fn temp_sibling(path: &Path) -> PathBuf {
    let parent = path.parent().filter(|p| !p.as_os_str().is_empty());
    let name = format!(
        ".archo-{}-{}.tmp",
        std::process::id(),
        NEXT_TEMP.fetch_add(1, Ordering::Relaxed)
    );
    match parent {
        Some(parent) => parent.join(name),
        None => PathBuf::from(name),
    }
}

fn save_replacing(attachment: &Attachment, path: &Path) -> Result<(), Trouble> {
    let temp = temp_sibling(path);
    if let Err(error) = attachment.save(&temp) {
        let _ = std::fs::remove_file(&temp);
        return Err(Trouble::new(error));
    }
    if std::fs::rename(&temp, path).is_err() {
        let _ = std::fs::remove_file(&temp);
        return Err(Trouble::new(SAVE_FAILED));
    }
    Ok(())
}

/// El selector pertenece a la ventana de Correo, no queda suelto detrás de ella.
fn file_dialog(app: &AppHandle) -> FileDialogBuilder<tauri::Wry> {
    let dialog = app.dialog().file();
    match app.get_webview_window("main") {
        Some(window) => dialog.set_parent(&window),
        None => dialog,
    }
}

#[tauri::command]
pub(crate) async fn folders(app: AppHandle, email: String) -> Result<Folders, Trouble> {
    crate::blocking(move || {
        let shared = app.state::<crate::Shared>();
        let (key, account) = resolve_account(&shared, &email)?;
        let result = account.folders();
        shared.mail.after_network(&key, &account);
        let found = result.map_err(trouble)?;
        Ok(Folders {
            list: found
                .list
                .into_iter()
                .map(|folder| Folder {
                    path: folder.path,
                    name: folder.name,
                    kind: folder_kind(folder.kind),
                })
                .collect(),
            unread: found.unread,
        })
    })
    .await
}

#[tauri::command]
pub(crate) async fn page(app: AppHandle, email: String, query: Query) -> Result<Page, Trouble> {
    crate::blocking(move || {
        let shared = app.state::<crate::Shared>();
        let (key, account) = resolve_account(&shared, &email)?;
        let start = query.start()?;
        let mailbox = query.mailbox;
        let filter = Filter {
            unread: query.unread,
            starred: query.starred,
            text: query.text,
        };
        let result = account.page(&mailbox, &filter, start);
        shared.mail.after_network(&key, &account);
        let page = result.map_err(trouble)?;
        Ok(Page {
            kept: page
                .kept
                .iter()
                .map(|status| Kept {
                    id: Place::text(status.id, &mailbox),
                    unread: status.unread,
                    starred: status.starred,
                })
                .collect(),
            total: page.total,
            position: page.position.map(|position| position.to_string()),
            more: page.more,
            letters: page
                .letters
                .into_iter()
                .filter_map(|letter| shown(letter, &mailbox))
                .collect(),
        })
    })
    .await
}

#[tauri::command]
pub(crate) async fn read(app: AppHandle, email: String, id: String) -> Result<Body, Trouble> {
    crate::blocking(move || {
        let shared = app.state::<crate::Shared>();
        let (key, account) = resolve_account(&shared, &email)?;
        if let Some(body) = shared.mail.lookup(&key, &id) {
            return Ok(body);
        }
        let place = Place::parse(&id)?;
        let result = account.read(&place.mailbox, place.id);
        shared.mail.after_network(&key, &account);
        let letter = result.map_err(trouble)?;
        // Si la cuenta se quitó mientras llegaba, su correo no vuelve a la memoria.
        if !crate::lock(&shared.live).contains_key(&key) {
            return Err(Trouble::sign_in_again());
        }
        shared.mail.store_letter(&key, id, letter)
    })
    .await
}

#[tauri::command]
pub(crate) async fn mark(
    app: AppHandle,
    email: String,
    id: String,
    change: Mark,
) -> Result<(), Trouble> {
    crate::blocking(move || {
        let shared = app.state::<crate::Shared>();
        let (key, account) = resolve_account(&shared, &email)?;
        let place = Place::parse(&id)?;
        let result = account.change(&place.mailbox, place.id, change.change());
        shared.mail.after_network(&key, &account);
        result.map_err(trouble)
    })
    .await
}

#[tauri::command]
pub(crate) async fn send(app: AppHandle, email: String, message: Outgoing) -> Result<(), Trouble> {
    crate::blocking(move || {
        let shared = app.state::<crate::Shared>();
        let (key, account) = resolve_account(&shared, &email)?;
        let files = shared.mail.resolve_drafts(&message.files)?;
        let in_reply_to = match &message.in_reply_to {
            Some(id) => match shared.mail.cached_message_id(&key, id) {
                Some(found) => found,
                None => {
                    let place = Place::parse(id)?;
                    let result = account.read(&place.mailbox, place.id);
                    shared.mail.after_network(&key, &account);
                    let letter = result.map_err(trouble)?;
                    message_id(&letter)
                }
            },
            None => None,
        };
        let draft = draft(&message, files, in_reply_to);
        let result = account.send(&draft);
        shared.mail.after_network(&key, &account);
        result.map_err(trouble)?;
        shared.mail.consume_drafts(&message.files);
        Ok(())
    })
    .await
}

#[tauri::command]
pub(crate) async fn pick_files(
    app: AppHandle,
    held: Vec<String>,
) -> Result<Vec<FileInfo>, Trouble> {
    crate::blocking(move || {
        let shared = app.state::<crate::Shared>();
        let (held_count, held_bytes) = shared.mail.held_usage(&held)?;
        if held_count > MAX_FILES {
            return Err(Trouble::new(TOO_MANY_FILES));
        }
        let picked = file_dialog(&app)
            .set_title("Adjuntar archivos")
            .blocking_pick_files();
        let Some(paths) = picked else {
            return Ok(Vec::new());
        };
        if paths.is_empty() {
            return Ok(Vec::new());
        }
        if held_count + paths.len() > MAX_FILES {
            return Err(Trouble::new(TOO_MANY_FILES));
        }
        let mut used = held_bytes;
        let mut loaded = Vec::with_capacity(paths.len());
        for file in paths {
            let path = file
                .into_path()
                .map_err(|_| Trouble::new(READ_PATH_FAILED))?;
            let attachment = Attachment::load(&path, used).map_err(trouble)?;
            used = used.saturating_add(attachment.data.len());
            loaded.push(attachment);
        }
        Ok(shared.mail.add_drafts(loaded))
    })
    .await
}

#[tauri::command]
pub(crate) async fn keep_files(
    app: AppHandle,
    tokens: Vec<String>,
) -> Result<Vec<FileInfo>, Trouble> {
    crate::blocking(move || {
        let shared = app.state::<crate::Shared>();
        shared.mail.keep(&tokens)
    })
    .await
}

#[tauri::command]
pub(crate) async fn drop_files(app: AppHandle, tokens: Vec<String>) -> Result<(), Trouble> {
    crate::blocking(move || {
        let shared = app.state::<crate::Shared>();
        shared.mail.drop_drafts(&tokens);
        Ok(())
    })
    .await
}

#[tauri::command]
pub(crate) async fn save_file(app: AppHandle, token: String) -> Result<bool, Trouble> {
    crate::blocking(move || {
        let shared = app.state::<crate::Shared>();
        let attachment = shared.mail.attachment(&token)?;
        let picked = file_dialog(&app)
            .set_title("Guardar adjunto")
            .set_file_name(&attachment.name)
            .blocking_save_file();
        let Some(file) = picked else {
            return Ok(false);
        };
        let path = file.into_path().map_err(|_| Trouble::new(SAVE_FAILED))?;
        save_replacing(&attachment, &path)?;
        Ok(true)
    })
    .await
}

#[tauri::command]
pub(crate) async fn open_link(app: AppHandle, url: String) -> Result<(), Trouble> {
    crate::blocking(move || {
        let url = validate_link(&url)?;
        app.opener()
            .open_url(url.to_string(), None::<&str>)
            .map_err(|_| Trouble::new(OPEN_FAILED))
    })
    .await
}

#[tauri::command]
pub(crate) fn set_unsaved(shared: State<'_, crate::Shared>, unsaved: bool) {
    shared.mail.set_unsaved(unsaved);
}

pub(crate) fn on_window_event<R: Runtime>(window: &Window<R>, event: &WindowEvent) {
    let WindowEvent::CloseRequested { api, .. } = event else {
        return;
    };
    if !window.state::<crate::Shared>().mail.has_unsaved() {
        return;
    }
    api.prevent_close();
    if !window.state::<crate::Shared>().mail.claim_close_dialog() {
        return;
    }
    let win = window.clone();
    window
        .dialog()
        .message("Tienes borradores sin enviar. Si cierras, se perderán.")
        .title("¿Cerrar Correo?")
        .kind(MessageDialogKind::Warning)
        // Esc o cerrar el aviso equivalen a cancelar: deben conservar los borradores.
        .buttons(MessageDialogButtons::OkCancelCustom(
            "Cerrar sin enviar".into(),
            "Seguir editando".into(),
        ))
        .parent(window)
        .show(move |discard| {
            {
                let shared = win.state::<crate::Shared>();
                shared.mail.release_close_dialog();
            }
            if discard {
                let _ = win.destroy();
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn attachment(name: &str, data: &[u8]) -> Attachment {
        Attachment {
            name: name.into(),
            data: Arc::from(data),
        }
    }

    fn content(text: &str, files: Vec<Attachment>) -> Content {
        Content {
            text: text.into(),
            files,
            ..Default::default()
        }
    }

    #[test]
    fn cache_evicts_by_count_and_removes_tokens() {
        let mut store = Store::default();
        let mut first_token = String::new();
        for index in 0..13 {
            let files = if index == 0 {
                vec![attachment("a.txt", b"uno")]
            } else {
                Vec::new()
            };
            let body = store
                .put_body(
                    "a@example.org",
                    format!("id{index}"),
                    content("texto", files),
                )
                .unwrap();
            if index == 0 {
                first_token = body.files[0].token.clone();
                assert!(first_token.starts_with('r'));
                assert!(store.received.contains_key(&first_token));
            }
        }
        assert_eq!(store.caches["a@example.org"].bodies.len(), MAX_BODIES);
        assert!(store.lookup("a@example.org", "id0").is_none());
        assert!(store.lookup("a@example.org", "id1").is_some());
        assert!(!store.received.contains_key(&first_token));
    }

    #[test]
    fn cache_evicts_by_bytes_and_removes_tokens() {
        let mut store = Store::default();
        let chunk = vec![7u8; 9 * 1024 * 1024];
        let mut tokens = Vec::new();
        for index in 0..3 {
            let body = store
                .put_body(
                    "b@example.org",
                    format!("id{index}"),
                    content("", vec![attachment("grande.bin", &chunk)]),
                )
                .unwrap();
            tokens.push(body.files[0].token.clone());
        }
        assert_eq!(store.caches["b@example.org"].bodies.len(), 2);
        assert!(store.caches["b@example.org"].bytes <= MAX_CACHE_BYTES);
        assert!(store.lookup("b@example.org", "id0").is_none());
        assert!(store.lookup("b@example.org", "id1").is_some());
        assert!(!store.received.contains_key(&tokens[0]));
        assert!(store.received.contains_key(&tokens[1]));
        assert!(store.received.contains_key(&tokens[2]));
    }

    #[test]
    fn keep_drop_and_resolution_keep_tokens_apart() {
        let mut store = Store::default();
        let body = store
            .put_body(
                "c@example.org",
                "1.2.3".into(),
                content("hola", vec![attachment("nota.txt", b"datos")]),
            )
            .unwrap();
        let received = body.files[0].token.clone();
        assert!(received.starts_with('r'));

        assert!(store
            .resolve_drafts(std::slice::from_ref(&received))
            .is_err());
        let copied = store.keep(std::slice::from_ref(&received)).unwrap();
        let draft_token = copied[0].token.clone();
        assert!(draft_token.starts_with('c'));
        assert_ne!(draft_token, received);
        assert!(Arc::ptr_eq(
            &store.received[&received].data,
            &store.drafts[&draft_token].data
        ));

        let resolved = store
            .resolve_drafts(std::slice::from_ref(&draft_token))
            .unwrap();
        assert_eq!(&*resolved[0].data, b"datos");
        assert!(store.keep(&["r9999".to_string()]).is_err());

        store.drop_drafts(&["c9999".to_string(), received.clone()]);
        assert!(store.drafts.contains_key(&draft_token));
        assert!(store.received.contains_key(&received));

        store.consume_drafts(std::slice::from_ref(&draft_token));
        assert!(!store.drafts.contains_key(&draft_token));
        assert!(store.resolve_drafts(&[draft_token]).is_err());

        store.forget_account("c@example.org");
        assert!(store.caches.is_empty());
        assert!(!store.received.contains_key(&received));
    }

    #[test]
    fn links_only_allow_plain_http_and_https() {
        for valid in [
            "http://example.org",
            "https://example.org/a?b=1#c",
            "https://usuario.invalid:8443/",
        ] {
            assert!(validate_link(valid).is_ok(), "{valid}");
        }
        let too_long = format!("https://example.org/{}", "a".repeat(MAX_LINK_BYTES));
        for invalid in [
            "javascript:alert(1)".to_string(),
            "file:///tmp/a".to_string(),
            "mailto:a@example.org".to_string(),
            "ftp://example.org".to_string(),
            "http://user@example.org".to_string(),
            "https://user:pass@example.org".to_string(),
            "http://".to_string(),
            "https://".to_string(),
            "https://example.org/a\nb".to_string(),
            "https://example.org/\u{0}".to_string(),
            too_long,
        ] {
            assert!(validate_link(&invalid).is_err(), "{invalid}");
        }
    }

    #[test]
    fn json_uses_the_names_from_the_view_contract() {
        let letter = Letter {
            id: "1.2.3".into(),
            name: "Ana".into(),
            address: "ana@example.org".into(),
            to_name: "Luis".into(),
            to_address: "luis@example.org".into(),
            reply_to: "r@example.org".into(),
            subject: "Hola".into(),
            date: 10,
            preview: "texto".into(),
            unread: true,
            starred: false,
        };
        let value = serde_json::to_value(&letter).unwrap();
        assert_eq!(
            value,
            serde_json::json!({
                "id": "1.2.3",
                "name": "Ana",
                "address": "ana@example.org",
                "toName": "Luis",
                "toAddress": "luis@example.org",
                "replyTo": "r@example.org",
                "subject": "Hola",
                "date": 10,
                "preview": "texto",
                "unread": true,
                "starred": false,
            })
        );
        let trouble = serde_json::to_value(Trouble {
            message: "sesión".into(),
            sign_in: true,
        })
        .unwrap();
        assert_eq!(
            trouble,
            serde_json::json!({"message": "sesión", "signIn": true})
        );
        assert_eq!(
            serde_json::from_str::<Mark>(r#"{"unread":false}"#).unwrap(),
            Mark::Unread(Unread { unread: false })
        );
        assert_eq!(
            serde_json::from_str::<Mark>(r#"{"starred":true}"#).unwrap(),
            Mark::Starred(Starred { starred: true })
        );
        for bad in [
            r#"{}"#,
            r#"{"unread":true,"starred":true}"#,
            r#"{"unread":true,"extra":true}"#,
            r#"{"unread":"no"}"#,
        ] {
            assert!(serde_json::from_str::<Mark>(bad).is_err(), "{bad}");
        }
        assert_eq!(
            serde_json::to_value(Mark::Unread(Unread { unread: true })).unwrap(),
            serde_json::json!({"unread": true})
        );
        let outgoing: Outgoing = serde_json::from_str(
            r#"{"to":"a@b","subject":"s","text":"t","files":[],"inReplyTo":null}"#,
        )
        .unwrap();
        assert!(outgoing.in_reply_to.is_none());
    }

    #[test]
    fn a_message_id_travels_with_its_folder() {
        let id = RemoteId::new(7, 103, 77);
        for mailbox in ["INBOX", "[Gmail]/Todos", "a/b.c/1.2.3"] {
            let place = Place::parse(&Place::text(id, mailbox)).unwrap();
            assert!(place.id == id && place.mailbox == mailbox);
        }
        for bad in ["7.103.77", "x/INBOX", ""] {
            assert!(Place::parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn queries_start_at_the_newest_message_by_default() {
        let query = |json: &str| serde_json::from_str::<Query>(json);
        let start = |json: &str| query(json).unwrap().start().unwrap();
        assert_eq!(start(r#"{"mailbox":"INBOX"}"#), Start::Newest);
        assert_eq!(
            start(r#"{"mailbox":"INBOX","after":"7.10.3","again":null}"#),
            Start::After("7.10.3".parse().unwrap())
        );
        assert_eq!(
            start(r#"{"mailbox":"INBOX","again":"7.10.3"}"#),
            Start::Again("7.10.3".parse().unwrap())
        );
        assert!(query(r#"{"mailbox":"INBOX","after":"x"}"#)
            .unwrap()
            .start()
            .is_err());
        assert!(query(r#"{"mailbox":"INBOX","ruta":"/etc"}"#).is_err());
    }

    #[test]
    fn a_failed_removal_keeps_the_saved_token_known() {
        let mail = Mail::default();
        mail.note_saved("Ana@example.org", "uno");
        assert_eq!(
            mail.forget_secret("ana@example.org", || Err("no")),
            Err("no")
        );
        assert!(crate::lock(&mail.saved).contains_key("ana@example.org"));
        assert_eq!(
            mail.forget_secret("ANA@example.org", || Ok::<_, ()>(())),
            Ok(())
        );
        assert!(crate::lock(&mail.saved).is_empty());
    }

    #[test]
    fn save_replacing_overwrites_and_leaves_no_temporary_files() {
        let dir = std::env::temp_dir().join(format!(
            "archo-mail-puente-{}-{}",
            std::process::id(),
            NEXT_TEMP.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let target = dir.join("nota.txt");
        std::fs::write(&target, b"viejo").unwrap();
        let file = attachment("nota.txt", b"nuevo");
        save_replacing(&file, &target).unwrap();
        assert_eq!(std::fs::read(&target).unwrap(), b"nuevo");
        let entries: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert_eq!(entries, vec![std::ffi::OsString::from("nota.txt")]);

        let blocked = dir.join("carpeta");
        std::fs::create_dir(&blocked).unwrap();
        assert!(save_replacing(&file, &blocked).is_err());
        let mut entries: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        entries.sort();
        assert_eq!(
            entries,
            vec![
                std::ffi::OsString::from("carpeta"),
                std::ffi::OsString::from("nota.txt"),
            ]
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
