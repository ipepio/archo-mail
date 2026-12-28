//! Secretos en el almacén del sistema: Secret Service, Llavero o Credenciales de Windows.
//! Sin almacén no hay alternativa en disco: quien llama mantiene la sesión solo en memoria.
use super::Result;

/// Servicio con el que se registran las cuentas de Correo en el almacén del sistema.
const SERVICE: &str = "org.archo.mail";

/// El equipo no tiene almacén de claves o está bloqueado.
pub const UNAVAILABLE: &str = "Este equipo no tiene un almacén de claves disponible. Tendrás que volver a entrar al abrir Correo.";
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

pub fn save(email: &str, secret: &str) -> Result<()> {
    open(email)?
        .set_secret(secret.as_bytes())
        .map_err(translate)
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
