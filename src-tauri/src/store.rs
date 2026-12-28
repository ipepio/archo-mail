//! Archivos de la app: perfiles sin secretos y registro OAuth de esta instalación.
use archo_post::oauth::{Client, Service};
use serde::{Deserialize, Serialize};
use std::io::{ErrorKind, Read, Write};
use std::path::Path;

const READ: &str = "No se pudieron leer las cuentas guardadas. El archivo no se ha modificado.";
const WRITE: &str = "No se pudieron guardar las cuentas. Comprueba el espacio y los permisos.";
const MAX_FILE: u64 = 256 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Provider {
    Google,
    Microsoft,
}

impl From<Provider> for Service {
    fn from(value: Provider) -> Self {
        match value {
            Provider::Google => Service::Google,
            Provider::Microsoft => Service::Microsoft,
        }
    }
}

/// Nunca contiene contraseñas ni tokens: esos van al almacén del sistema.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Profile {
    pub email: String,
    pub name: String,
    /// Presente si se entra por el navegador; los servidores salen del proveedor.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub service: Option<Provider>,
    #[serde(default)]
    pub imap: String,
    #[serde(default)]
    pub smtp: String,
    #[serde(default)]
    pub starttls: bool,
    /// La clave está en el almacén del sistema y habrá que borrarla al quitar la cuenta.
    #[serde(default)]
    pub remembered: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Registration {
    id: String,
    secret: Option<String>,
}

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Clients {
    google: Option<Registration>,
    microsoft: Option<Registration>,
}

fn read(path: &Path) -> Result<Option<String>, &'static str> {
    let file = match std::fs::File::open(path) {
        Ok(file) => file,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(READ),
    };
    let mut text = String::new();
    file.take(MAX_FILE)
        .read_to_string(&mut text)
        .map_err(|_| READ)?;
    Ok(Some(text))
}

pub fn profiles(dir: &Path) -> Result<Vec<Profile>, &'static str> {
    match read(&dir.join("accounts.json"))? {
        Some(text) => serde_json::from_str(&text).map_err(|_| READ),
        None => Ok(Vec::new()),
    }
}

fn write(dir: &Path, profiles: &[Profile]) -> Result<(), &'static str> {
    let text = serde_json::to_string_pretty(profiles).map_err(|_| WRITE)?;
    std::fs::create_dir_all(dir).map_err(|_| WRITE)?;
    let temp = dir.join("accounts.json.new");
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    // Sin secretos, pero las direcciones tampoco son asunto de otros usuarios del equipo.
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut file = options.open(&temp).map_err(|_| WRITE)?;
    file.write_all(text.as_bytes())
        .and_then(|_| file.sync_all())
        .map_err(|_| WRITE)?;
    drop(file);
    std::fs::rename(temp, dir.join("accounts.json")).map_err(|_| WRITE)
}

pub fn upsert(dir: &Path, profile: Profile) -> Result<(), &'static str> {
    let mut all = profiles(dir)?;
    match all
        .iter_mut()
        .find(|p| p.email.eq_ignore_ascii_case(&profile.email))
    {
        Some(old) => *old = profile,
        None => all.push(profile),
    }
    write(dir, &all)
}

pub fn remove(dir: &Path, email: &str) -> Result<(), &'static str> {
    let mut all = profiles(dir)?;
    all.retain(|p| !p.email.eq_ignore_ascii_case(email));
    write(dir, &all)
}

/// `oauth.json` lo crea quien instala la app; ver README. Sin él no hay botón de acceso.
pub fn client(dir: &Path, provider: Provider) -> Option<Client> {
    let clients: Clients = serde_json::from_str(&read(&dir.join("oauth.json")).ok()??).ok()?;
    let found = match provider {
        Provider::Google => clients.google,
        Provider::Microsoft => clients.microsoft,
    }?;
    (!found.id.trim().is_empty()).then(|| Client {
        id: found.id.trim().into(),
        secret: found.secret.filter(|s| !s.trim().is_empty()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn profile(email: &str) -> Profile {
        Profile {
            email: email.into(),
            name: "Ejemplo".into(),
            service: None,
            imap: "imap.example.org".into(),
            smtp: "smtp.example.org".into(),
            starttls: true,
            remembered: false,
        }
    }

    #[test]
    fn profiles_roundtrip_and_a_broken_file_is_never_overwritten() {
        let dir = std::env::temp_dir().join(format!("archo-mail-app-{}", std::process::id()));
        assert_eq!(profiles(&dir), Ok(vec![]));
        upsert(&dir, profile("a@example.org")).unwrap();
        upsert(&dir, profile("A@Example.org")).unwrap();
        upsert(&dir, profile("b@example.org")).unwrap();
        assert_eq!(profiles(&dir).unwrap().len(), 2);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = dir
                .join("accounts.json")
                .metadata()
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o077, 0);
        }
        remove(&dir, "A@EXAMPLE.ORG").unwrap();
        assert_eq!(profiles(&dir), Ok(vec![profile("b@example.org")]));

        assert!(client(&dir, Provider::Google).is_none());
        std::fs::write(
            dir.join("oauth.json"),
            r#"{"google":{"id":" x ","secret":""}}"#,
        )
        .unwrap();
        let google = client(&dir, Provider::Google).unwrap();
        assert_eq!((google.id.as_str(), google.secret), ("x", None));
        assert!(client(&dir, Provider::Microsoft).is_none());

        std::fs::write(dir.join("accounts.json"), "{roto").unwrap();
        assert!(upsert(&dir, profile("c@example.org")).is_err());
        assert_eq!(
            std::fs::read_to_string(dir.join("accounts.json")).unwrap(),
            "{roto"
        );
        std::fs::remove_dir_all(dir).unwrap();
    }
}
