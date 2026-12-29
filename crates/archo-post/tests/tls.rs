//! Contra tests/mail-fixture.py: servidor y certificado de bucle local efímeros.
use archo_post::{Account, Change, Filter, Letter, Page, Start, INBOX};
use std::path::{Path, PathBuf};

fn endpoint(key: &str) -> String {
    format!(
        "127.0.0.1:{}",
        std::env::var(key).unwrap().parse::<u16>().unwrap()
    )
}

fn inbox(account: &Account) -> archo_post::Result<Page> {
    account.page(INBOX, &Filter::default(), Start::Newest)
}

fn cert() -> PathBuf {
    std::env::var_os("ARCHO_TEST_CERT").unwrap().into()
}

#[test]
#[ignore = "ejecutar con python3 tests/mail-fixture.py"]
fn local_mail() {
    let incoming = endpoint("ARCHO_TEST_IMAP");
    let outgoing = endpoint("ARCHO_TEST_SMTP");
    let account = |password: &str| {
        Account::new("a@example.org", password.into(), &incoming, &outgoing, true).unwrap()
    };
    assert!(inbox(&account("incorrecta")).is_err());
    let user = account("ejemplo");
    let letters = inbox(&user).unwrap().letters;
    assert_eq!(letters.len(), 1);
    assert!(letters[0].unread);
    let id = letters[0].remote.unwrap();
    let letter = user.read(INBOX, id).unwrap();
    assert_eq!(letter.subject, "Mensaje de prueba");
    assert_eq!(letter.content.unwrap().text.trim(), "Hola");
    user.change(INBOX, id, Change::Starred(true)).unwrap();
    user.release();
    // El servidor corta la primera sesión nueva; la lectura siguiente se recupera sola.
    assert_eq!(user.read(INBOX, id).unwrap().subject, "Mensaje de prueba");
    assert_eq!(user.read(INBOX, id).unwrap().subject, "Mensaje de prueba");
    user.release();
    // Respuesta NO en una sesión reutilizada: se devuelve el error sin reintentar.
    assert_eq!(user.read(INBOX, id).unwrap().subject, "Mensaje de prueba");
    assert!(user.read(INBOX, id).is_err());
    let mut draft = Letter::mailto("mailto:b@example.org?subject=Respuesta&body=Recibido").unwrap();
    user.send(&draft).unwrap();
    draft.address = "rechazado@example.org".into();
    assert!(user.send(&draft).is_err());
}

#[test]
#[ignore = "ejecutar con python3 tests/mail-fixture.py"]
fn local_oauth_xoauth2() {
    let cert = cert();
    let account = |token: &str| {
        Account::configured(
            "a@example.org",
            token.into(),
            &endpoint("ARCHO_TEST_OAUTH_IMAP"),
            &endpoint("ARCHO_TEST_OAUTH_SMTP"),
            true,
            true,
            Some(&cert),
        )
        .unwrap()
    };
    let user = account("token-sintetico");
    let letters = inbox(&user).unwrap().letters;
    assert_eq!(letters.len(), 1);
    let draft = Letter::mailto("mailto:b@example.org?subject=Respuesta&body=Recibido").unwrap();
    user.send(&draft).unwrap();
    user.release();
    let rejected = account("token-rechazado");
    assert!(inbox(&rejected).is_err());
    assert!(rejected.send(&draft).is_err());
}

#[test]
#[ignore = "ejecutar con python3 tests/mail-fixture.py"]
fn local_implicit_tls_and_bridge_certificate() {
    let cert = cert();
    let port = std::env::var("ARCHO_TEST_IMPLICIT_SMTP").unwrap();
    let draft = Letter::mailto("mailto:b@example.org?subject=Respuesta&body=Recibido").unwrap();
    let account = |smtp: &str, bridge: Option<&Path>| {
        Account::configured(
            "a@example.org",
            "ejemplo".into(),
            "127.0.0.1:993",
            smtp,
            false,
            false,
            bridge,
        )
        .unwrap()
    };
    // Fase 2 no confía en el certificado efímero por el almacén del host.
    assert!(account(&format!("127.0.0.1:{port}"), None)
        .send(&draft)
        .is_err());
    // El PEM local de la cuenta sí lo acepta para 127.0.0.1.
    account(&format!("127.0.0.1:{port}"), Some(&cert))
        .send(&draft)
        .unwrap();
    // La verificación de identidad TLS sigue activa: localhost no está en el certificado.
    assert!(account(&format!("localhost:{port}"), Some(&cert))
        .send(&draft)
        .is_err());
}
