use super::*;
use lettre::message::{header::ContentType, MultiPart, SinglePart};
use lettre::transport::smtp::authentication::{Credentials, Mechanism};
use lettre::transport::smtp::client::{Certificate, Tls, TlsParameters};
use lettre::{Message, SmtpTransport, Transport};
use percent_encoding::percent_decode_str;

const LINK: &str = "Enlace de correo no válido. Redacta el mensaje manualmente.";

fn decode(s: &str) -> Result<String> {
    let decoded = percent_decode_str(s).decode_utf8().map_err(|_| LINK)?;
    if decoded.contains('\0') {
        return Err(LINK);
    }
    Ok(decoded.into_owned())
}

impl Letter {
    /// Solo precarga campos visibles. Nunca admite cabeceras arbitrarias, ficheros ni envío.
    pub fn mailto(uri: &str) -> Result<Self> {
        if uri.len() > 32 * 1024 || uri.contains('#') {
            return Err(LINK);
        }
        let (scheme, rest) = uri.split_once(':').ok_or(LINK)?;
        if !scheme.eq_ignore_ascii_case("mailto") {
            return Err(LINK);
        }
        let (to, query) = rest.split_once('?').unwrap_or((rest, ""));
        let to = decode(to)?;
        if !to.is_empty() {
            address(&to).map_err(|_| LINK)?;
        }
        let mut subject = String::new();
        let mut text = String::new();
        for pair in query.split('&') {
            let Some((key, value)) = pair.split_once('=') else {
                continue;
            };
            if key.eq_ignore_ascii_case("subject") {
                subject = decode(value)?;
                if subject.chars().any(char::is_control) {
                    return Err(LINK);
                }
            } else if key.eq_ignore_ascii_case("body") {
                text = decode(value)?.replace("\r\n", "\n");
            }
        }
        Ok(Self {
            address: to,
            subject,
            content: Some(Content {
                text,
                ..Default::default()
            }),
            ..Default::default()
        })
    }
}

impl Account {
    fn authentication(&self) -> Option<Vec<Mechanism>> {
        self.oauth.then(|| vec![Mechanism::Xoauth2])
    }

    fn build_message(&self, draft: &Letter) -> Result<Message> {
        let body = draft.content.as_ref().ok_or("Falta el mensaje.")?;
        if draft.subject.chars().any(char::is_control) || draft.subject.len() > 998 {
            return Err("Revisa el asunto: debe caber en una línea de 998 bytes.");
        }
        if body.text.len() > MAX_BODY {
            return Err("El mensaje supera los 256 KiB. Acorta el texto.");
        }
        if body.text.trim().is_empty() && body.files.is_empty() {
            return Err("Escribe un mensaje o adjunta un archivo.");
        }
        if body.files.iter().map(|f| f.data.len()).sum::<usize>() > MAX_FILE {
            return Err(TOO_BIG);
        }
        let mut builder = Message::builder()
            .from(address(&self.email)?.into())
            .to(address(draft.address.trim())?.into())
            .subject(&draft.subject)
            .message_id(None);
        if let Some(id) = &body.message_id {
            if id.len() <= 250
                && id
                    .bytes()
                    .all(|b| b.is_ascii_graphic() && b != b'<' && b != b'>')
            {
                builder = builder
                    .in_reply_to(format!("<{id}>"))
                    .references(format!("<{id}>"));
            }
        }
        let plain = SinglePart::plain(body.text.clone());
        let result = if body.files.is_empty() {
            builder.singlepart(plain)
        } else {
            let mut parts = MultiPart::mixed().singlepart(plain);
            for file in &body.files {
                parts = parts.singlepart(
                    lettre::message::Attachment::new(file_name(&file.name)).body(
                        file.data.to_vec(),
                        ContentType::parse("application/octet-stream").unwrap(),
                    ),
                );
            }
            builder.multipart(parts)
        };
        result.map_err(|_| "No se pudo preparar el mensaje. Revisa el destinatario y los adjuntos.")
    }

    /// Conexión, TLS y autenticación sin enviar nada.
    pub fn check_send(&self) -> Result<()> {
        match self.transport()?.test_connection() {
            Ok(true) => Ok(()),
            Err(e) if e.is_permanent() || e.is_transient() => Err(
                "El servidor no permite enviar desde esta cuenta. Puedes leer el correo; revisa en la web de tu proveedor si el envío SMTP está activado.",
            ),
            _ => Err("No se pudo comprobar el envío. Revisa la red y el servidor de salida."),
        }
    }

    fn transport(&self) -> Result<SmtpTransport> {
        let secret = self.secret()?;
        let mut builder = if let Some(pem) = &self.bridge_cert {
            let cert = Certificate::from_pem(pem)
                .map_err(|_| "No se pudo preparar la conexión segura. Revisa el servidor SMTP.")?;
            let params = TlsParameters::builder(self.smtp.host.clone())
                .add_root_certificate(cert)
                .build()
                .map_err(|_| "No se pudo preparar la conexión segura. Revisa el servidor SMTP.")?;
            let tls = if self.starttls {
                Tls::Required(params)
            } else {
                Tls::Wrapper(params)
            };
            SmtpTransport::builder_dangerous(&self.smtp.host)
                .port(self.smtp.port)
                .tls(tls)
        } else if self.starttls {
            SmtpTransport::starttls_relay(&self.smtp.host)
                .map_err(|_| "No se pudo preparar la conexión segura. Revisa el servidor SMTP.")?
                .port(self.smtp.port)
        } else {
            SmtpTransport::relay(&self.smtp.host)
                .map_err(|_| "No se pudo preparar la conexión segura. Revisa el servidor SMTP.")?
                .port(self.smtp.port)
        };
        if let Some(mechanisms) = self.authentication() {
            builder = builder.authentication(mechanisms);
        }
        Ok(builder
            .credentials(Credentials::new(self.email.clone(), secret))
            .timeout(Some(TIMEOUT))
            .build())
    }

    pub fn send(&self, draft: &Letter) -> Result<()> {
        let message = self.build_message(draft)?;
        self.transport()?.send(&message).map_err(|e| {
            if e.is_permanent() || e.is_transient() {
                "El servidor SMTP rechazó el envío. Revisa la cuenta y el destinatario. Conservas el borrador."
            } else {
                "Envío sin confirmar. Conservas el borrador. Comprueba el correo de tu proveedor antes de reintentar."
            }
        })?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn mailto_is_not_a_command() {
        let draft = Letter::mailto("mailto:a+tag@example.org?subject=Un%20d%C3%ADa&body=Hola%0D%0A%26&bcc=x&attach=file:///tmp/a").unwrap();
        assert_eq!(draft.address, "a+tag@example.org");
        assert_eq!(draft.subject, "Un día");
        let body = draft.content.unwrap();
        assert_eq!(body.text, "Hola\n&");
        assert!(body.files.is_empty());
        for link in [
            "file:///tmp",
            "mailto:x%00",
            "mailto:?subject=a%0Abcc:evil",
            "mailto:?body=%FF",
            "mailto:one@example.org,two@example.org",
        ] {
            assert!(Letter::mailto(link).is_err());
        }
    }

    #[test]
    fn oauth_uses_xoauth2_only_and_password_keeps_default_mechanisms() {
        let oauth = Account::configured(
            "a@example.org",
            "token-123".into(),
            "imap.gmail.com",
            "smtp.gmail.com",
            true,
            true,
            None,
        )
        .unwrap();
        assert_eq!(oauth.authentication(), Some(vec![Mechanism::Xoauth2]));
        let response = Mechanism::Xoauth2
            .response(
                &Credentials::new(oauth.email.clone(), oauth.password.clone()),
                None,
            )
            .unwrap();
        assert_eq!(
            response,
            "user=a@example.org\x01auth=Bearer token-123\x01\x01"
        );
        assert!(Mechanism::Xoauth2
            .response(
                &Credentials::new(oauth.email.clone(), oauth.password.clone()),
                Some("challenge")
            )
            .is_err());

        let password = Account::configured(
            "a@example.org",
            "clave".into(),
            "imap.mail.me.com",
            "smtp.mail.me.com",
            true,
            false,
            None,
        )
        .unwrap();
        assert_eq!(password.authentication(), None);
    }

    #[test]
    fn builds_utf8_multipart_and_rejects_header_injection() {
        let account = Account::new("a@example.org", "test".into(), "a", "b", true).unwrap();
        let mut draft =
            Letter::mailto("mailto:b@example.org?subject=Re%3A%20caf%C3%A9&body=Hola").unwrap();
        let content = draft.content.as_mut().unwrap();
        content.message_id = Some("id@example.org".into());
        content.files.push(Attachment {
            name: "a.txt".into(),
            data: Arc::from(&b"ok"[..]),
        });
        let bytes = account.build_message(&draft).unwrap().formatted();
        let msg = mail_parser::MessageParser::default().parse(&bytes).unwrap();
        assert_eq!(msg.subject(), Some("Re: café"));
        assert_eq!(&*msg.attachments().next().unwrap().decoded(), b"ok");
        assert!(String::from_utf8_lossy(&bytes).contains("In-Reply-To: <id@example.org>"));
        draft.subject.push_str("\r\nBcc: other@example.org");
        assert!(account.build_message(&draft).is_err());
    }
}
