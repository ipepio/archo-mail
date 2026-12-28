use super::*;
use std::fs::File;
use std::net::IpAddr;

/// Perfil de proveedor para rellenar los ajustes de cuenta en la interfaz.
pub struct Preset {
    pub name: &'static str,
    pub imap: &'static str,
    pub smtp: &'static str,
    pub starttls: bool,
    pub oauth: bool,
    pub hint: &'static str,
}

pub const PRESETS: &[Preset] = &[
    Preset {
        name: "Manual",
        imap: "",
        smtp: "",
        starttls: true,
        oauth: false,
        hint: "Escribe los servidores del proveedor. Puedes indicar el puerto tras dos puntos.",
    },
    Preset {
        name: "Gmail",
        imap: "imap.gmail.com",
        smtp: "smtp.gmail.com",
        starttls: true,
        oauth: true,
        hint: "Usa una contraseña de aplicación si tu cuenta lo permite, o un token de acceso OAuth2.",
    },
    Preset {
        name: "Outlook.com",
        imap: "outlook.office365.com",
        smtp: "smtp-mail.outlook.com",
        starttls: true,
        oauth: true,
        hint: "Usa autenticación OAuth2 (XOAUTH2) con un token de acceso de tu cuenta Microsoft.",
    },
    Preset {
        name: "iCloud",
        imap: "imap.mail.me.com",
        smtp: "smtp.mail.me.com",
        starttls: true,
        oauth: false,
        hint: "Escribe tu dirección completa de iCloud (@icloud.com, @me.com o @mac.com) y una contraseña de aplicación.",
    },
    Preset {
        name: "Zoho",
        imap: "imap.zoho.com",
        smtp: "smtp.zoho.com",
        starttls: true,
        oauth: false,
        hint: "Usa una contraseña de aplicación y ajusta el servidor a tu región de Zoho (zoho.eu, zoho.in, zoho.com.au…) si no es la global.",
    },
    Preset {
        name: "Proton Bridge",
        imap: "127.0.0.1:1143",
        smtp: "127.0.0.1:1025",
        starttls: false,
        oauth: false,
        hint: "Configura SSL para IMAP y SMTP en Proton Mail Bridge. Usa la contraseña de Bridge y selecciona su certificado PEM local.",
    },
];

const MAX_CERT: u64 = 128 * 1024;
const CERT_READ: &str =
    "No se pudo leer el certificado PEM del puente local. Exporta un certificado válido.";
const CERT_LOCAL: &str =
    "El certificado del puente solo se admite para servidores en 127.0.0.1 o localhost.";
const TOKEN: &str =
    "Introduce un token de acceso OAuth2 válido, sin espacios ni caracteres de control.";

fn is_loopback(host: &str) -> bool {
    host.eq_ignore_ascii_case("localhost")
        || host
            .parse::<IpAddr>()
            .map(|ip| ip.is_loopback())
            .unwrap_or(false)
}

fn read_cert(path: &Path) -> Result<Vec<u8>> {
    // Evita bloquearse con una FIFO o leer un archivo arbitrariamente grande.
    if !path.is_file() {
        return Err(CERT_READ);
    }
    let file = File::open(path).map_err(|_| CERT_READ)?;
    if !file.metadata().map_err(|_| CERT_READ)?.is_file() {
        return Err(CERT_READ);
    }
    let mut pem = Vec::new();
    file.take(MAX_CERT + 1)
        .read_to_end(&mut pem)
        .map_err(|_| CERT_READ)?;
    if pem.is_empty() || pem.len() as u64 > MAX_CERT {
        return Err(CERT_READ);
    }
    native_tls::Certificate::from_pem(&pem).map_err(|_| CERT_READ)?;
    Ok(pem)
}

impl Account {
    /// Configura una cuenta con contraseña de aplicación o token OAuth2 XOAUTH2.
    #[allow(clippy::too_many_arguments)]
    pub fn configured(
        email: &str,
        secret: String,
        imap: &str,
        smtp: &str,
        starttls: bool,
        oauth: bool,
        bridge_cert: Option<&Path>,
    ) -> Result<Self> {
        let email = address(email.trim())?.to_string();
        let imap = Endpoint::parse(imap, 993)?;
        let smtp = Endpoint::parse(smtp, if starttls { 587 } else { 465 })?;
        if oauth {
            // Un token Bearer nunca es una contraseña normal: sin espacios ni controles.
            if secret.is_empty()
                || secret.len() > 4096
                || !secret.bytes().all(|b| b.is_ascii_graphic())
            {
                return Err(TOKEN);
            }
        } else if secret.is_empty() || secret.chars().any(char::is_control) {
            return Err("Introduce la contraseña de aplicación de tu proveedor.");
        }
        let bridge_cert = match bridge_cert {
            Some(path) => {
                if !is_loopback(&imap.host) || !is_loopback(&smtp.host) {
                    return Err(CERT_LOCAL);
                }
                Some(read_cert(path)?)
            }
            None => None,
        };
        Ok(Self {
            email,
            password: secret,
            imap,
            smtp,
            starttls,
            oauth,
            bridge_cert,
            live: std::sync::Mutex::new(None),
            session: None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static NEXT: AtomicUsize = AtomicUsize::new(0);

    fn temp_file(contents: &[u8]) -> std::path::PathBuf {
        let path = std::env::temp_dir().join(format!(
            "archo-post-providers-{}-{}.pem",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let mut file = File::create_new(&path).unwrap();
        file.write_all(contents).unwrap();
        path
    }

    #[test]
    fn presets_cover_the_supported_providers_in_order() {
        let names: Vec<&str> = PRESETS.iter().map(|p| p.name).collect();
        assert_eq!(
            names,
            [
                "Manual",
                "Gmail",
                "Outlook.com",
                "iCloud",
                "Zoho",
                "Proton Bridge"
            ]
        );
        assert!(PRESETS.iter().all(|p| !p.hint.is_empty()));
        let gmail = &PRESETS[1];
        assert_eq!(
            (gmail.imap, gmail.smtp, gmail.starttls, gmail.oauth),
            ("imap.gmail.com", "smtp.gmail.com", true, true)
        );
        assert!(gmail.hint.contains("contraseña de aplicación"));
        let outlook = &PRESETS[2];
        assert_eq!(
            (outlook.imap, outlook.smtp, outlook.starttls, outlook.oauth),
            ("outlook.office365.com", "smtp-mail.outlook.com", true, true)
        );
        let icloud = &PRESETS[3];
        assert_eq!(
            (icloud.imap, icloud.smtp, icloud.starttls, icloud.oauth),
            ("imap.mail.me.com", "smtp.mail.me.com", true, false)
        );
        assert!(icloud.hint.contains("dirección completa"));
        let zoho = &PRESETS[4];
        assert_eq!(
            (zoho.imap, zoho.smtp, zoho.starttls, zoho.oauth),
            ("imap.zoho.com", "smtp.zoho.com", true, false)
        );
        assert!(zoho.hint.contains("región"));
        let proton = &PRESETS[5];
        assert_eq!(
            (proton.imap, proton.smtp, proton.starttls, proton.oauth),
            ("127.0.0.1:1143", "127.0.0.1:1025", false, false)
        );
        assert!(proton.hint.contains("SSL") && proton.hint.contains("PEM"));
        let manual = &PRESETS[0];
        assert!(manual.imap.is_empty() && manual.smtp.is_empty());
    }

    #[test]
    fn configured_validates_secret_oauth_and_endpoints() {
        let account = Account::configured(
            " a@example.org ",
            "token-de-acceso".into(),
            "imap.gmail.com",
            "smtp.gmail.com",
            true,
            true,
            None,
        )
        .unwrap();
        assert_eq!(account.email(), "a@example.org");
        assert_eq!(account.incoming(), "imap.gmail.com");
        assert_eq!(account.outgoing(), "smtp.gmail.com");
        assert!(account.starttls() && account.oauth);
        assert_eq!(
            Account::configured(
                "a@example.org",
                "token con espacio".into(),
                "imap.gmail.com",
                "smtp.gmail.com",
                true,
                true,
                None
            )
            .err(),
            Some(TOKEN)
        );
        assert!(Account::configured(
            "a@example.org",
            "token\r\nX".into(),
            "imap.gmail.com",
            "smtp.gmail.com",
            true,
            true,
            None
        )
        .is_err());
        assert!(Account::configured(
            "a@example.org",
            "".into(),
            "imap.gmail.com",
            "smtp.gmail.com",
            true,
            true,
            None
        )
        .is_err());
        // Una contraseña normal no admite el valor especial del preset si se pide OAuth,
        // pero sí en modo contraseña sin oauth.
        let password = Account::configured(
            "a@example.org",
            "clave-de-aplicación".into(),
            "imap.mail.me.com",
            "smtp.mail.me.com",
            true,
            false,
            None,
        )
        .unwrap();
        assert!(!password.oauth && password.bridge_cert.is_none());
        let bridge = Account::configured(
            "a@example.org",
            "clave-del-puente".into(),
            "127.0.0.1:1143",
            "127.0.0.1:1025",
            true,
            false,
            None,
        )
        .unwrap();
        assert_eq!(bridge.incoming(), "127.0.0.1:1143");
        assert_eq!(bridge.outgoing(), "127.0.0.1:1025");
    }

    #[test]
    fn bridge_certificate_rejects_missing_invalid_huge_and_non_loopback() {
        // No se usa ningún certificado real ni se abre ninguna conexión.
        let missing = std::env::temp_dir().join(format!(
            "archo-post-missing-{}-{}.pem",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        assert_eq!(
            Account::configured(
                "a@example.org",
                "clave".into(),
                "imap.example.org",
                "smtp.example.org",
                true,
                false,
                Some(&missing)
            )
            .err(),
            Some(CERT_LOCAL)
        );
        assert_eq!(
            Account::configured(
                "a@example.org",
                "clave".into(),
                "127.0.0.1:1143",
                "smtp.example.org",
                true,
                false,
                Some(&missing)
            )
            .err(),
            Some(CERT_LOCAL)
        );
        assert_eq!(
            Account::configured(
                "a@example.org",
                "clave".into(),
                "127.0.0.1:1143",
                "127.0.0.1:1025",
                true,
                false,
                Some(&missing)
            )
            .err(),
            Some(CERT_READ)
        );

        let invalid = temp_file(b"not a pem");
        assert_eq!(
            Account::configured(
                "a@example.org",
                "clave".into(),
                "localhost:1143",
                "localhost:1025",
                true,
                false,
                Some(&invalid)
            )
            .err(),
            Some(CERT_READ)
        );
        std::fs::remove_file(invalid).unwrap();

        let huge = temp_file(&vec![b'A'; MAX_CERT as usize + 1]);
        assert_eq!(
            Account::configured(
                "a@example.org",
                "clave".into(),
                "127.0.0.1:1143",
                "127.0.0.1:1025",
                true,
                false,
                Some(&huge)
            )
            .err(),
            Some(CERT_READ)
        );
        std::fs::remove_file(huge).unwrap();
    }
}
