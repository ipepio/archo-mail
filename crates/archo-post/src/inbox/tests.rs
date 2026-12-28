use super::*;
use imap::Authenticator;
use std::cell::RefCell;
use std::io::Cursor;
use std::rc::Rc;

// El cliente y su parser son los de producción. Solo el transporte se sustituye.
struct Fixture(Cursor<Vec<u8>>);
impl Read for Fixture {
    fn read(&mut self, data: &mut [u8]) -> io::Result<usize> {
        self.0.read(data)
    }
}
impl Write for Fixture {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        Ok(data.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

struct Chunked(Cursor<Vec<u8>>);
impl Read for Chunked {
    fn read(&mut self, data: &mut [u8]) -> io::Result<usize> {
        let len = data.len().min(1);
        self.0.read(&mut data[..len])
    }
}
impl Write for Chunked {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        Ok(data.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn login_live<S: Read + Write>(transport: S) -> Live<S> {
    let budget = Arc::new(AtomicU64::new(BUDGET));
    let mut client = imap::Client::new(Limited {
        inner: transport,
        budget: Arc::clone(&budget),
    });
    client.read_greeting().unwrap();
    let session = client
        .login("user", "fixture")
        .map_err(|(err, _)| err)
        .unwrap();
    Live {
        session,
        budget,
        selected: None,
        used: SystemTime::now(),
    }
}

fn live(response: &str) -> Live<Fixture> {
    let input = format!("* OK ready\r\na1 OK logged in\r\n{response}");
    login_live(Fixture(Cursor::new(input.into_bytes())))
}

fn live_chunked(response: &str) -> Live<Chunked> {
    let input = format!("* OK ready\r\na1 OK logged in\r\n{response}");
    login_live(Chunked(Cursor::new(input.into_bytes())))
}
struct Capture {
    input: Cursor<Vec<u8>>,
    written: Rc<RefCell<Vec<u8>>>,
}
impl Read for Capture {
    fn read(&mut self, data: &mut [u8]) -> io::Result<usize> {
        self.input.read(data)
    }
}
impl Write for Capture {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        self.written.borrow_mut().extend_from_slice(data);
        Ok(data.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[test]
fn xoauth2_authenticator_uses_bearer_token_without_login_fallback() {
    let auth = Xoauth2 {
        email: "a@example.org",
        token: "token-123",
    };
    assert_eq!(
        auth.process(&[]),
        "user=a@example.org\x01auth=Bearer token-123\x01\x01"
    );
    assert!(auth.process(b"error challenge").is_empty());

    let written = Rc::new(RefCell::new(Vec::new()));
    let input = "* OK ready\r\n+ \r\na1 OK done\r\n";
    let mut client = imap::Client::new(Capture {
        input: Cursor::new(input.as_bytes().to_vec()),
        written: Rc::clone(&written),
    });
    client.read_greeting().unwrap();
    client
        .authenticate("XOAUTH2", &auth)
        .map_err(|(err, _)| err)
        .unwrap();
    let sent = String::from_utf8(written.borrow().clone()).unwrap();
    assert!(sent.contains("a1 AUTHENTICATE XOAUTH2\r\n"));
    assert!(sent.contains("dXNlcj1hQGV4YW1wbGUub3JnAWF1dGg9QmVhcmVyIHRva2VuLTEyMwEB\r\n"));
    assert!(!sent.contains("LOGIN"));

    let denied = Rc::new(RefCell::new(Vec::new()));
    let input = "* OK ready\r\n+ \r\na1 NO denied\r\n";
    let mut client = imap::Client::new(Capture {
        input: Cursor::new(input.as_bytes().to_vec()),
        written: Rc::clone(&denied),
    });
    client.read_greeting().unwrap();
    assert!(client
        .authenticate("XOAUTH2", &auth)
        .map_err(|(err, _)| err)
        .is_err());
    let sent = String::from_utf8(denied.borrow().clone()).unwrap();
    assert!(!sent.contains("LOGIN"));
}

const SELECT: &str = "* 1 EXISTS\r\n* OK [UIDVALIDITY 25] stable\r\na2 OK selected\r\n";
const ID: RemoteId = RemoteId {
    validity: 25,
    uid: 103,
    size: 77,
};

#[test]
fn partial_fetch_decodes_names_html_and_flags_without_markup() {
    let raw = "From: =?utf-8?Q?In=C3=A9s?= <i@example.org>\r\nReply-To: r@example.org\r\nSubject: Prueba\r\nContent-Type: text/html; charset=utf-8\r\n\r\n<p>Hola <b>equipo</b></p><img src=\"https://example.invalid/a\">";
    let response = format!("{SELECT}* 1 FETCH (UID 103 FLAGS (\\Flagged) RFC822.SIZE {} BODY[]<0> {{{}}}\r\n{raw})\r\na3 OK fetched\r\n", raw.len(), raw.len());
    let mut s = live(&response);
    let mut messages = snapshot(&mut s).unwrap();
    let message = messages.pop().unwrap();
    assert!(message.unread && message.starred && message.content.is_none());
    assert_eq!(message.name, "Inés");
    assert_eq!(message.reply_to, "r@example.org");
    assert!(message.preview.contains("Hola equipo"));
    assert!(!message.preview.contains('<'));
}

#[test]
fn empty_denied_and_reconnected_are_different() {
    let mut denied = live("a2 NO permission denied\r\n");
    assert!(snapshot(&mut denied).is_err());
    let mut empty = live("* 0 EXISTS\r\na2 OK selected\r\n");
    assert!(snapshot(&mut empty).unwrap().is_empty());
    assert!(snapshot(&mut live(SELECT)).is_err());
}

fn fetch_one(raw: &str) -> crate::Letter {
    let response = format!(
        "{SELECT}* 1 FETCH (UID 103 RFC822.SIZE {} BODY[]<0> {{{}}}\r\n{raw})\r\na3 OK fetched\r\n",
        raw.len(),
        raw.len()
    );
    let mut s = live(&response);
    snapshot(&mut s).unwrap().pop().unwrap()
}

#[test]
fn parse_reads_thread_headers_excerpt_and_ignores_attachments() {
    let raw = "Message-ID: <m1@example.org>\r\nReferences: <viejo@example.org>\r\nIn-Reply-To: <m1@example.org>\r\nSubject: Re: Prueba\r\nContent-Type: multipart/mixed; boundary=b\r\n\r\n--b\r\nContent-Type: text/plain\r\n\r\ncuerpo real\r\n--b\r\nContent-Type: text/plain; name=\"nota.txt\"\r\nContent-Disposition: attachment; filename=\"nota.txt\"\r\n\r\nadjunto secreto\r\n--b--\r\n";
    let msg = fetch_one(raw);
    assert_eq!(msg.message_id.as_deref(), Some("m1@example.org"));
    assert_eq!(msg.references, vec!["viejo@example.org", "m1@example.org"]);
    assert!(msg.excerpt.contains("cuerpo real"));
    assert!(!msg.excerpt.contains("adjunto secreto"));
    assert!(msg.content.is_none());
}

#[test]
fn parse_bounds_ids_references_and_excerpt() {
    let refs = (0..40)
        .map(|i| format!("<r{i}@x>"))
        .collect::<Vec<_>>()
        .join(" ");
    let long = format!("<{}@x>", "a".repeat(300));
    let raw = format!(
        "Message-ID: {long}\r\nReferences: {refs}\r\nSubject: Limites\r\n\r\n{}",
        "v".repeat(9000)
    );
    let msg = fetch_one(&raw);
    assert!(msg.message_id.is_none());
    assert_eq!(msg.references.len(), 32);
    assert_eq!(msg.references[0], "r8@x");
    assert_eq!(msg.references[31], "r39@x");
    assert_eq!(msg.excerpt.chars().count(), 8000);
}

fn thread_letter(id: &str, subject: &str, references: &[&str], text: &str) -> crate::Letter {
    crate::Letter {
        name: "Nombre Privado".into(),
        address: "privada@example.org".into(),
        subject: subject.into(),
        message_id: (!id.is_empty()).then(|| id.to_string()),
        references: references.iter().map(|s| s.to_string()).collect(),
        excerpt: format!("recorte {text}"),
        content: Some(crate::Content {
            text: text.into(),
            files: vec![crate::Attachment {
                name: "adjunto.txt".into(),
                data: std::sync::Arc::from(&b"contenido adjunto"[..]),
            }],
            message_id: None,
        }),
        ..Default::default()
    }
}

#[test]
fn thread_context_uses_explicit_headers_once_within_limits() {
    let inbox = vec![
        thread_letter("a@x", "Original", &[], "primero"),
        thread_letter("b@x", "Re: Original", &["a@x"], "segundo"),
        thread_letter("c@x", "Re: Original", &["b@x"], "tercero"),
        thread_letter("d@x", "Re: Original", &["c@x"], "cuarto"),
        thread_letter("e@x", "Re: Original", &[], "ajeno mismo asunto"),
    ];
    let context = crate::thread_context(&inbox, 3);
    assert_eq!(context.len(), 3);
    assert!(context[0].contains("segundo"));
    assert!(context[1].contains("tercero"));
    assert!(context[2].contains("cuarto"));
    assert!(!context
        .iter()
        .any(|m| m.contains("primero") || m.contains("ajeno")));
    for message in &context {
        assert!(message.starts_with("Asunto: Re: Original\n\n"));
        assert!(message.chars().count() <= 8000);
        assert!(!message.contains("privada@example.org"));
        assert!(!message.contains("Nombre Privado"));
        assert!(!message.contains("adjunto.txt"));
        assert!(!message.contains("contenido adjunto"));
    }
    assert!(crate::thread_context(&[], 0).is_empty());
    assert!(crate::thread_context(&inbox, 99).is_empty());
}

#[test]
fn thread_context_avoids_cycles_duplicate_and_ambiguous_ids() {
    let cycle = vec![
        thread_letter("x@x", "Uno", &["y@x"], "equis"),
        thread_letter("y@x", "Dos", &["x@x"], "ye"),
    ];
    let context = crate::thread_context(&cycle, 0);
    assert_eq!(context.len(), 2);
    assert!(context[0].contains("ye") && context[1].contains("equis"));

    let duplicates = vec![
        thread_letter("dup@x", "Dup", &[], "dup uno"),
        thread_letter("dup@x", "Dup", &[], "dup dos"),
        thread_letter("hijo@x", "Hijo", &["dup@x"], "hijo"),
    ];
    let context = crate::thread_context(&duplicates, 2);
    assert_eq!(context.len(), 1);
    assert!(context[0].contains("hijo"));
    assert!(!context[0].contains("dup"));
}

#[test]
fn thread_context_prefers_content_and_caps_each_message() {
    let letter = thread_letter("largo@x", "Largo", &[], &"z".repeat(9000));
    let context = crate::thread_context(&[letter], 0);
    assert_eq!(context.len(), 1);
    assert!(context[0].starts_with("Asunto: Largo\n\n"));
    assert_eq!(context[0].chars().count(), 8000);
    assert!(context[0].contains('z'));
    assert!(!context[0].contains("recorte"));

    let preview = crate::Letter {
        subject: "Solo vista previa".into(),
        excerpt: "texto de recorte".into(),
        content: None,
        ..Default::default()
    };
    assert_eq!(
        crate::thread_context(&[preview], 0),
        vec!["Asunto: Solo vista previa\n\ntexto de recorte".to_string()]
    );
}

#[test]
fn store_checks_mailbox_and_confirmed_flags() {
    let mut stale = live(SELECT);
    let wrong = RemoteId { validity: 24, ..ID };
    assert_eq!(
        store(&mut stale, wrong, Change::Starred(true)).map_err(Fault::message),
        Err(STALE)
    );
    let data =
        format!("{SELECT}a3 OK stored\r\n* 1 FETCH (UID 103 FLAGS (\\Seen))\r\na4 OK fetched\r\n");
    assert_eq!(
        store(&mut live(&data), ID, Change::Unread(false)).map_err(Fault::message),
        Ok(())
    );
    assert_eq!(
        store(&mut live(&data), ID, Change::Starred(true)).map_err(Fault::message),
        Err(CHANGE)
    );
    assert_eq!(
        store(
            &mut live(&format!("{SELECT}a3 NO forbidden\r\n")),
            ID,
            Change::Starred(true)
        )
        .map_err(Fault::message),
        Err(CHANGE)
    );
}

#[test]
fn account_is_send_and_sync() {
    fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<Account>();
    assert_send_sync::<Arc<Account>>();
}

#[test]
fn budget_is_reset_per_operation_and_cuts_when_exhausted() {
    let budget = Arc::new(AtomicU64::new(4));
    let mut limited = Limited {
        inner: Cursor::new(b"abcdefgh".to_vec()),
        budget: Arc::clone(&budget),
    };
    let mut out = [0u8; 8];
    assert_eq!(limited.read(&mut out).unwrap(), 4);
    assert_eq!(&out[..4], b"abcd");
    assert_eq!(limited.read(&mut out).unwrap(), 0);
    assert_eq!(limited.read(&mut out).unwrap(), 0);
    budget.store(4, Ordering::Relaxed);
    assert_eq!(limited.read(&mut out).unwrap(), 4);
    assert_eq!(&out[..4], b"efgh");
    assert_eq!(limited.read(&mut out).unwrap(), 0);

    let raw = "Subject: Hola\r\n\r\nHola";
    let response = format!(
        "{SELECT}* 1 FETCH (UID 103 FLAGS () RFC822.SIZE {} BODY[]<0> {{{}}}\r\n{raw})\r\na3 OK fetched\r\n",
        raw.len(),
        raw.len()
    );
    let mut reset = live_chunked(&response);
    reset.budget.store(0, Ordering::Relaxed);
    assert_eq!(
        execute(&mut reset, snapshot)
            .map_err(Fault::message)
            .unwrap()
            .len(),
        1
    );
    let mut cut = live_chunked(&response);
    let result = execute(&mut cut, |live| {
        live.budget.store(5, Ordering::Relaxed);
        snapshot(live)
    });
    assert!(result.is_err());
}

#[test]
fn read_skips_examine_when_mailbox_is_already_selected() {
    let raw = "Subject: Hola\r\n\r\nHola";
    let response = format!(
        "* 1 FETCH (UID 103 FLAGS () RFC822.SIZE {} BODY[]<0> {{{}}}\r\n{raw})\r\na2 OK fetched\r\n",
        raw.len(),
        raw.len()
    );
    for writable in [false, true] {
        let mut mailbox = live(&response);
        mailbox.selected = Some(Selected {
            writable,
            validity: 25,
        });
        let letter = read_message(&mut mailbox, ID)
            .map_err(Fault::message)
            .unwrap();
        assert_eq!(letter.subject, "Hola");
    }
}

#[test]
fn change_selects_once_and_keeps_writable_selection() {
    let response = format!(
        "{SELECT}a3 OK stored\r\n* 1 FETCH (UID 103 FLAGS (\\Seen))\r\na4 OK fetched\r\n\
         a5 OK stored\r\n* 1 FETCH (UID 103 FLAGS (\\Seen))\r\na6 OK fetched\r\n"
    );
    let mut mailbox = live(&response);
    mailbox.selected = Some(Selected {
        writable: false,
        validity: 25,
    });
    store(&mut mailbox, ID, Change::Unread(false))
        .map_err(Fault::message)
        .unwrap();
    assert!(mailbox.selected.unwrap().writable);
    store(&mut mailbox, ID, Change::Unread(false))
        .map_err(Fault::message)
        .unwrap();
}
