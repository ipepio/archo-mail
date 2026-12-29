//! Secretos en el almacén del sistema: Secret Service, Llavero o Credenciales de Windows.
//! Sin almacén no hay alternativa en disco: quien llama mantiene la sesión solo en memoria.
use super::Result;

/// Servicio con el que se registran las cuentas de Correo en el almacén del sistema.
const SERVICE: &str = "org.archo.mail";

/// El equipo no tiene almacén de claves o está bloqueado.
pub const UNAVAILABLE: &str = "Este equipo no tiene un almacén de claves disponible. Tendrás que volver a entrar al abrir Correo.";
/// Se canceló el diálogo del sistema que lo crea.
const NOT_CREATED: &str =
    "No se ha creado el almacén de claves, así que tendrás que volver a entrar al abrir Correo.";
const NOT_TEXT: &str =
    "La clave guardada para esta cuenta no se puede leer. Vuelve a entrar al abrir Correo.";
const NO_ACCOUNT: &str = "Falta la dirección de la cuenta.";

/// `Ok(None)` si no hay nada guardado para esa cuenta.
pub fn load(email: &str) -> Result<Option<String>> {
    let entry = open(email)?;
    match entry.get_secret() {
        Ok(bytes) => match String::from_utf8(bytes) {
            Ok(secret) => Ok(Some(secret)),
            Err(_) => Err(NOT_TEXT),
        },
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(error) => Err(translate(error)),
    }
}

/// Puede abrir el diálogo del sistema para crear o desbloquear el almacén, y esperar a él.
pub fn save(email: &str, secret: &str) -> Result<()> {
    let entry = open(email)?;
    match entry.set_secret(secret.as_bytes()) {
        // En un escritorio recién instalado el servicio funciona, pero no hay dónde guardar.
        Err(_) if create_default()? => entry.set_secret(secret.as_bytes()).map_err(translate),
        result => result.map_err(translate),
    }
}

/// Crea el depósito predeterminado si falta. `false` si ya existía: el fallo era otro.
/// La contraseña la pide el sistema; Correo no llega a verla.
#[cfg(all(
    unix,
    not(any(target_os = "macos", target_os = "ios", target_os = "android"))
))]
fn create_default() -> Result<bool> {
    use secret_service::{blocking::SecretService, EncryptionType, Error};
    // Por esta conexión no viaja ningún secreto.
    let service = SecretService::connect(EncryptionType::Plain).map_err(|_| UNAVAILABLE)?;
    match service.get_default_collection() {
        Err(Error::NoResult) => {}
        Err(_) => return Err(UNAVAILABLE),
        Ok(_) => return Ok(false),
    }
    let created = service.create_collection("Claves", "default").map(|_| true);
    created.map_err(|error| match error {
        Error::Prompt => NOT_CREATED,
        _ => UNAVAILABLE,
    })
}

#[cfg(not(all(
    unix,
    not(any(target_os = "macos", target_os = "ios", target_os = "android"))
)))]
fn create_default() -> Result<bool> {
    Ok(false)
}

/// Borrar algo que no existe es un éxito.
pub fn forget(email: &str) -> Result<()> {
    match open(email)?.delete_credential() {
        Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
        Err(error) => Err(translate(error)),
    }
}

/// Usuario del almacén: la dirección en minúsculas y sin espacios alrededor.
fn normalize(email: &str) -> String {
    email.trim().to_lowercase()
}

fn open(email: &str) -> Result<keyring::Entry> {
    let user = normalize(email);
    if user.is_empty() {
        return Err(NO_ACCOUNT);
    }
    keyring::Entry::new(SERVICE, &user).map_err(translate)
}

/// Nunca se muestra el detalle del almacén ni el secreto.
fn translate(error: keyring::Error) -> &'static str {
    match error {
        keyring::Error::BadEncoding(_) => NOT_TEXT,
        _ => UNAVAILABLE,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn account_key_is_trimmed_and_lowercase() {
        assert_eq!(normalize("  Persona@Example.ORG\n"), "persona@example.org");
        assert_eq!(normalize("persona@example.org"), "persona@example.org");
        assert_eq!(normalize("   "), "");
    }

    #[test]
    fn empty_account_is_rejected_before_touching_the_store() {
        assert_eq!(open("  ").err(), Some(NO_ACCOUNT));
    }

    #[test]
    fn store_errors_become_short_messages_without_details() {
        let locked = keyring::Error::NoStorageAccess(Box::new(std::io::Error::other(
            "org.freedesktop.secretaservice: bloqueo-secreto",
        )));
        assert_eq!(translate(locked), UNAVAILABLE);
        assert_eq!(translate(keyring::Error::NoDefaultStore), UNAVAILABLE);
        assert_eq!(
            translate(keyring::Error::PlatformFailure(Box::new(
                std::io::Error::other("detalle-privado")
            ))),
            UNAVAILABLE
        );
        assert_eq!(
            translate(keyring::Error::NotSupportedByStore("detalle".into())),
            UNAVAILABLE
        );
        assert_eq!(
            translate(keyring::Error::BadEncoding(vec![0xff, 0xfe])),
            NOT_TEXT
        );
        assert!(!UNAVAILABLE.contains("secreto") && UNAVAILABLE.contains("volver a entrar"));
    }

    #[test]
    #[ignore = "necesita un Secret Service aislado"]
    fn round_trip_in_the_system_store() {
        let email = "cuenta-ficticia-de-prueba@example.org";
        let _ = forget(email);
        assert_eq!(load(email).unwrap(), None);
        save(email, "primera-clave").unwrap();
        assert_eq!(
            load(" Cuenta-Ficticia-De-Prueba@Example.org ").unwrap(),
            Some("primera-clave".to_string())
        );
        save(email, "segunda-clave").unwrap();
        assert_eq!(load(email).unwrap().as_deref(), Some("segunda-clave"));
        forget(email).unwrap();
        assert_eq!(load(email).unwrap(), None);
        forget(email).unwrap();
    }
}
