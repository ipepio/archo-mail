//! Carpetas del servidor y texto de búsqueda en la sintaxis de IMAP.
use super::*;
use base64::Engine as _;
use imap_proto::NameAttribute;

pub const INBOX: &str = "INBOX";
const MAX_FOLDERS: usize = 500;
const MAX_WORDS: usize = 8;
const MAX_QUERY: usize = 200;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FolderKind {
    Inbox,
    All,
    Archive,
    Starred,
    Important,
    Sent,
    Drafts,
    Spam,
    Trash,
    Other,
}

/// Carpeta de la cuenta. `path` es el nombre exacto del servidor; `name`, el legible.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Folder {
    pub path: String,
    pub name: String,
    pub kind: FolderKind,
}

/// Carpetas y mensajes sin leer de Recibidos, si el servidor los cuenta.
pub struct Folders {
    pub list: Vec<Folder>,
    pub unread: Option<u32>,
}

/// Qué parte de una carpeta se pide. Por defecto, entera.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Filter {
    pub unread: bool,
    pub starred: bool,
    pub text: String,
}

/// Lo que el servidor sabe hacer y cambia la forma de buscar.
#[derive(Clone, Copy, Default)]
pub(super) struct Abilities {
    pub gmail: bool,
    pub literals: bool,
}

pub(super) fn folders<S: Read + Write>(live: &mut Live<S>) -> std::result::Result<Folders, Fault> {
    let names = live
        .session
        .list(None, Some("\"*\""))
        .map_err(|err| fault(err, PROTOCOL))?;
    let mut list: Vec<Folder> = Vec::new();
    for name in names.iter() {
        let hidden = name.attributes().iter().any(|attribute| match attribute {
            NameAttribute::NoSelect => true,
            NameAttribute::Extension(other) => other.eq_ignore_ascii_case("\\NonExistent"),
            _ => false,
        });
        let path = name.name();
        if hidden || !valid_path(path) || list.iter().any(|known| known.path == path) {
            continue;
        }
        let readable = field(&decode_utf7(path));
        list.push(Folder {
            kind: kind(name.attributes(), &readable, name.delimiter()),
            name: match name.delimiter() {
                Some(delimiter) if !delimiter.is_empty() => readable.replace(delimiter, " / "),
                _ => readable,
            },
            path: path.to_string(),
        });
        if list.len() == MAX_FOLDERS {
            break;
        }
    }
    // El contador es un extra: si el servidor lo niega, la lista sigue valiendo.
    let unread = match live.session.status(INBOX, "(UNSEEN)") {
        Ok(status) => status.unseen,
        Err(err) => match fault(err, PROTOCOL) {
            Fault::Lost(message) => return Err(Fault::Lost(message)),
            Fault::Answer(_) => None,
        },
    };
    Ok(Folders { list, unread })
}

/// El nombre viaja entre comillas en una sola línea: basta con que no pueda salir de ella.
pub(super) fn valid_path(path: &str) -> bool {
    !path.is_empty() && path.len() <= 1000 && !path.chars().any(char::is_control)
}

fn kind(attributes: &[NameAttribute<'_>], name: &str, delimiter: Option<&str>) -> FolderKind {
    if name.eq_ignore_ascii_case(INBOX) {
        return FolderKind::Inbox;
    }
    for attribute in attributes {
        return match attribute {
            NameAttribute::All => FolderKind::All,
            NameAttribute::Archive => FolderKind::Archive,
            NameAttribute::Flagged => FolderKind::Starred,
            NameAttribute::Sent => FolderKind::Sent,
            NameAttribute::Drafts => FolderKind::Drafts,
            NameAttribute::Junk => FolderKind::Spam,
            NameAttribute::Trash => FolderKind::Trash,
            NameAttribute::Extension(other) if other.eq_ignore_ascii_case("\\Important") => {
                FolderKind::Important
            }
            _ => continue,
        };
    }
    // Servidores sin SPECIAL-USE: solo nombres habituales, también dentro de INBOX.
    let leaf = match delimiter {
        Some(delimiter) if !delimiter.is_empty() => match name.split_once(delimiter) {
            Some((parent, leaf)) if parent.eq_ignore_ascii_case(INBOX) => leaf,
            _ => name,
        },
        _ => name,
    };
    match leaf.to_lowercase().as_str() {
        "sent" | "sent items" | "sent messages" | "sent mail" | "enviados" => FolderKind::Sent,
        "drafts" | "borradores" => FolderKind::Drafts,
        "junk" | "junk email" | "junk e-mail" | "spam" | "correo no deseado" => FolderKind::Spam,
        "trash" | "deleted items" | "deleted messages" | "papelera" => FolderKind::Trash,
        "archive" | "archivo" => FolderKind::Archive,
        _ => FolderKind::Other,
    }
}

/// UTF-7 modificado (RFC 3501, 5.1.3). Un tramo ilegible se deja como vino.
fn decode_utf7(raw: &str) -> String {
    let engine = base64::engine::GeneralPurpose::new(
        &base64::alphabet::IMAP_MUTF7,
        base64::engine::general_purpose::NO_PAD,
    );
    let mut out = String::new();
    let mut rest = raw;
    while let Some(start) = rest.find('&') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        let Some(end) = after.find('-') else {
            out.push_str(&rest[start..]);
            return out;
        };
        let run = &after[..end];
        if run.is_empty() {
            out.push('&');
        } else {
            let text = engine.decode(run).ok().and_then(|bytes| {
                let units: Vec<u16> = bytes
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|pair| u16::from_be_bytes(*pair))
                    .collect();
                String::from_utf16(&units).ok()
            });
            match text {
                Some(text) => out.push_str(&text),
                None => out.push_str(&rest[start..start + end + 2]),
            }
        }
        rest = &after[end + 1..];
    }
    out.push_str(rest);
    out
}

impl Filter {
    /// Criterio de UID SEARCH, o `None` si se pide la carpeta entera.
    pub(super) fn criteria(&self, abilities: Abilities) -> Option<String> {
        let mut parts = Vec::new();
        if self.unread {
            parts.push("UNSEEN".to_string());
        }
        if self.starred {
            parts.push("FLAGGED".to_string());
        }
        let text: String = self
            .text
            .chars()
            .map(|c| if c.is_control() { ' ' } else { c })
            .take(MAX_QUERY)
            .collect();
        let text = text.trim();
        if !text.is_empty() {
            if abilities.gmail {
                // La misma búsqueda que la caja de Gmail, con sus operadores.
                parts.push(format!("X-GM-RAW {}", string(text, abilities)));
            } else {
                parts.extend(
                    text.split_whitespace()
                        .take(MAX_WORDS)
                        .map(|word| format!("TEXT {}", string(word, abilities))),
                );
            }
        }
        if parts.is_empty() {
            return None;
        }
        let charset = if text.is_ascii() {
            ""
        } else {
            "CHARSET UTF-8 "
        };
        Some(format!("{charset}{}", parts.join(" ")))
    }

    pub(super) fn searches(&self) -> bool {
        !self.text.trim().is_empty()
    }
}

/// Texto de quien busca, ya sin saltos de línea. Con acentos hace falta un literal.
fn string(text: &str, abilities: Abilities) -> String {
    if !text.is_ascii() && abilities.literals {
        return format!("{{{}+}}\r\n{text}", text.len());
    }
    format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\""))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folder_names_are_readable_in_any_language() {
        assert_eq!(decode_utf7("Facturaci&APM-n"), "Facturación");
        assert_eq!(decode_utf7("&U,BTFw-/&ZeVnLIqe-"), "台北/日本語");
        assert_eq!(decode_utf7("Ventas &- compras"), "Ventas & compras");
        for broken in ["a&b", "x&!!-y", "&2D0-"] {
            assert_eq!(decode_utf7(broken), broken);
        }
    }

    #[test]
    fn kinds_come_from_the_server_and_then_from_common_names() {
        let sent = [NameAttribute::NoInferiors, NameAttribute::Sent];
        assert_eq!(kind(&sent, "[Gmail]/Enviados", Some("/")), FolderKind::Sent);
        assert_eq!(kind(&[], "Inbox", Some("/")), FolderKind::Inbox);
        assert_eq!(kind(&[], "INBOX.Trash", Some(".")), FolderKind::Trash);
        // Una carpeta propia que contiene la palabra no es la papelera.
        assert_eq!(kind(&[], "Trabajo/Trash", Some("/")), FolderKind::Other);
        assert_eq!(
            kind(&[NameAttribute::Extension("\\Important".into())], "x", None),
            FolderKind::Important
        );
    }

    #[test]
    fn searches_cannot_leave_their_argument() {
        let plain = Abilities::default();
        let gmail = Abilities {
            gmail: true,
            literals: true,
        };
        let text = |text: &str| Filter {
            text: text.into(),
            ..Default::default()
        };
        assert_eq!(Filter::default().criteria(gmail), None);
        assert_eq!(text("  ").criteria(gmail), None);
        assert_eq!(
            text("from:ana \"acta\"").criteria(gmail).unwrap(),
            "X-GM-RAW \"from:ana \\\"acta\\\"\""
        );
        assert_eq!(
            text("a\" ALL\r\na9 LOGOUT").criteria(plain).unwrap(),
            "TEXT \"a\\\"\" TEXT \"ALL\" TEXT \"a9\" TEXT \"LOGOUT\""
        );
        assert_eq!(
            text("reunión").criteria(gmail).unwrap(),
            "CHARSET UTF-8 X-GM-RAW {8+}\r\nreunión"
        );
        assert_eq!(
            text("reunión").criteria(plain).unwrap(),
            "CHARSET UTF-8 TEXT \"reunión\""
        );
        let unread = Filter {
            unread: true,
            text: "acta".into(),
            ..Default::default()
        };
        assert_eq!(unread.criteria(plain).unwrap(), "UNSEEN TEXT \"acta\"");
    }
}
