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
        abilities: None,
        used: SystemTime::now(),
    }
}

fn snapshot<S: Read + Write>(live: &mut Live<S>) -> std::result::Result<Vec<Letter>, Fault> {
    page(live, INBOX, &Filter::default(), Start::Newest).map(|page| page.letters)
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

/// Lo que contesta un servidor cuando se le piden los campos y el principio del texto.
fn head(raw: &str) -> String {
    let (header, text) = raw.split_at(raw.find("\r\n\r\n").unwrap() + 4);
    format!(
        "BODY[HEADER.FIELDS (FROM TO SUBJECT)] {{{}}}\r\n{header} BODY[TEXT]<0> {{{}}}\r\n{text}",
        header.len(),
        text.len()
    )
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
    let response = format!(
        "{SELECT}* 1 FETCH (UID 103 FLAGS (\\Flagged) RFC822.SIZE {} {})\r\na3 OK fetched\r\n",
        raw.len(),
        head(raw)
    );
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
        "{SELECT}* 1 FETCH (UID 103 RFC822.SIZE {} {})\r\na3 OK fetched\r\n",
        raw.len(),
        head(raw)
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
            html: None,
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
        store(&mut stale, INBOX, wrong, Change::Starred(true)).map_err(Fault::message),
        Err(STALE)
    );
    let data =
        format!("{SELECT}a3 OK stored\r\n* 1 FETCH (UID 103 FLAGS (\\Seen))\r\na4 OK fetched\r\n");
    assert_eq!(
        store(&mut live(&data), INBOX, ID, Change::Unread(false)).map_err(Fault::message),
        Ok(())
    );
    assert_eq!(
        store(&mut live(&data), INBOX, ID, Change::Starred(true)).map_err(Fault::message),
        Err(CHANGE)
    );
    assert_eq!(
        store(
            &mut live(&format!("{SELECT}a3 NO forbidden\r\n")),
            INBOX,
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
        "{SELECT}* 1 FETCH (UID 103 FLAGS () RFC822.SIZE {} {})\r\na3 OK fetched\r\n",
        raw.len(),
        head(raw)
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
        "* 1 FETCH (UID 103 FLAGS () RFC822.SIZE {} BODY[] {{{}}}\r\n{raw})\r\na2 OK fetched\r\n",
        raw.len(),
        raw.len()
    );
    for writable in [false, true] {
        let mut mailbox = live(&response);
        mailbox.selected = Some(Selected {
            mailbox: INBOX.into(),
            writable,
            validity: 25,
        });
        let letter = read_message(&mut mailbox, INBOX, ID)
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
        mailbox: INBOX.into(),
        writable: false,
        validity: 25,
    });
    store(&mut mailbox, INBOX, ID, Change::Unread(false))
        .map_err(Fault::message)
        .unwrap();
    assert!(mailbox.selected.as_ref().unwrap().writable);
    store(&mut mailbox, INBOX, ID, Change::Unread(false))
        .map_err(Fault::message)
        .unwrap();
}

#[test]
fn remote_ids_survive_the_trip_through_text() {
    let id = RemoteId::new(13, 71, 4_000_000_000);
    assert!(id.to_string().parse::<RemoteId>() == Ok(id));
    for bad in ["", "1.2", "1.2.3.4", "1.2.x", "-1.2.3", "1.2.4294967296"] {
        assert!(bad.parse::<RemoteId>().is_err(), "{bad}");
    }
}

/// Servidor con estado: responde a lo que se le pide y recuerda las órdenes.
struct Server {
    /// (uid, leído, destacado, asunto), por orden de llegada.
    mail: Vec<(u32, bool, bool, String)>,
    validity: u32,
    capability: &'static str,
    /// Los que encuentra cualquier búsqueda de texto.
    hits: Vec<u32>,
    out: std::collections::VecDeque<u8>,
    pending: Vec<u8>,
    seen: Rc<RefCell<Vec<String>>>,
}

impl Server {
    fn answer(&mut self, line: &str) -> Vec<u8> {
        let (tag, cmd) = line.split_once(' ').unwrap();
        self.seen.borrow_mut().push(cmd.to_string());
        let mut out = String::new();
        let row = |seq: usize, m: &(u32, bool, bool, String), body: bool| {
            let flags = match (m.1, m.2) {
                (true, true) => "\\Seen \\Flagged",
                (true, false) => "\\Seen",
                (false, true) => "\\Flagged",
                (false, false) => "",
            };
            let text = format!("Subject: {}\r\n\r\nHola", m.3);
            let body = if body {
                format!(
                    " INTERNALDATE \"01-Dec-2026 10:00:00 +0000\" {}",
                    head(&text)
                )
            } else {
                String::new()
            };
            format!(
                "* {seq} FETCH (UID {} FLAGS ({flags}) RFC822.SIZE 90{body})\r\n",
                m.0
            )
        };
        if cmd.starts_with("LOGIN") {
        } else if cmd.starts_with("EXAMINE") {
            out = format!(
                "* {} EXISTS\r\n* OK [UIDVALIDITY {}] ok\r\n",
                self.mail.len(),
                self.validity
            );
        } else if cmd == "CAPABILITY" {
            out = format!("* CAPABILITY {}\r\n", self.capability);
        } else if let Some(criteria) = cmd.strip_prefix("UID SEARCH ") {
            out.push_str("* SEARCH");
            for m in &self.mail {
                let ok = (!criteria.contains("UNSEEN") || !m.1)
                    && (!criteria.contains("FLAGGED") || m.2)
                    && (!criteria.contains('"') || self.hits.contains(&m.0));
                if ok {
                    out.push_str(&format!(" {}", m.0));
                }
            }
            out.push_str("\r\n");
        } else if let Some(rest) = cmd.strip_prefix("FETCH ") {
            let (range, items) = rest.split_once(' ').unwrap();
            let (low, high) = range.split_once(':').unwrap();
            let (low, high): (usize, usize) = (low.parse().unwrap(), high.parse().unwrap());
            assert!(
                low >= 1 && high <= self.mail.len() && high - low < 50,
                "{cmd}"
            );
            for seq in low..=high {
                out.push_str(&row(seq, &self.mail[seq - 1], items.contains("BODY")));
            }
        } else if let Some(rest) = cmd.strip_prefix("UID FETCH ") {
            let (set, items) = rest.split_once(' ').unwrap();
            for (index, m) in self.mail.iter().enumerate() {
                let asked = set.split(',').any(|part| match part.split_once(':') {
                    Some((low, high)) => {
                        (low.parse::<u32>().unwrap()..=high.parse().unwrap()).contains(&m.0)
                    }
                    None => part.parse() == Ok(m.0),
                });
                if asked {
                    out.push_str(&row(index + 1, m, items.contains("BODY")));
                }
            }
        } else {
            panic!("orden inesperada: {cmd}");
        }
        out.push_str(&format!("{tag} OK done\r\n"));
        out.into_bytes()
    }
}

#[derive(Clone)]
struct Wire(Rc<RefCell<Server>>);
impl Read for Wire {
    fn read(&mut self, data: &mut [u8]) -> io::Result<usize> {
        let mut server = self.0.borrow_mut();
        let count = data.len().min(server.out.len());
        for slot in &mut data[..count] {
            *slot = server.out.pop_front().unwrap();
        }
        Ok(count)
    }
}
impl Write for Wire {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        let mut server = self.0.borrow_mut();
        server.pending.extend_from_slice(data);
        if server.pending.ends_with(b"\r\n") {
            let line = String::from_utf8(std::mem::take(&mut server.pending)).unwrap();
            let answer = server.answer(line.trim_end());
            server.out.extend(answer);
        }
        Ok(data.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// `count` mensajes con uid 10, 20, 30…; los pares sin leer.
fn mailbox(count: u32) -> (Wire, Live<Wire>, Rc<RefCell<Vec<String>>>) {
    let seen = Rc::new(RefCell::new(Vec::new()));
    let wire = Wire(Rc::new(RefCell::new(Server {
        mail: (1..=count)
            .map(|n| (n * 10, n % 2 == 1, false, format!("m{n}")))
            .collect(),
        validity: 7,
        capability: "IMAP4rev1",
        hits: Vec::new(),
        out: b"* OK ready\r\n".iter().copied().collect(),
        pending: Vec::new(),
        seen: Rc::clone(&seen),
    })));
    let live = login_live(wire.clone());
    (wire, live, seen)
}

fn uids(page: &Page) -> Vec<u32> {
    page.letters.iter().map(uid_of).collect()
}

fn ask(live: &mut Live<Wire>, filter: &Filter, start: Start) -> Page {
    page(live, INBOX, filter, start)
        .map_err(Fault::message)
        .unwrap()
}

#[test]
fn pages_reach_every_message_even_if_some_disappear() {
    let (wire, mut live, _) = mailbox(130);
    let all = Filter::default();
    let first = ask(&mut live, &all, Start::Newest);
    assert_eq!(
        (first.letters.len(), first.total, first.more),
        (50, 130, true)
    );
    assert_eq!((uids(&first)[0], uids(&first)[49]), (1300, 810));
    assert_eq!(first.letters[0].date, 1_796_119_200);

    // Llega uno nuevo y se borran tres antiguos: ni saltos ni repetidos.
    {
        let mut server = wire.0.borrow_mut();
        server.mail.push((1310, false, false, "nuevo".into()));
        server.mail.retain(|m| ![100, 110, 820].contains(&m.0));
    }
    let mut seen = uids(&first);
    let mut position = first.position.unwrap();
    loop {
        let next = ask(&mut live, &all, Start::After(position));
        assert!(!next.letters.is_empty());
        seen.extend(uids(&next));
        position = next.position.unwrap();
        if !next.more {
            break;
        }
    }
    let expected: Vec<u32> = (1..=130)
        .rev()
        .map(|n| n * 10)
        .filter(|uid| ![100, 110].contains(uid))
        .collect();
    assert_eq!(seen, expected);

    // Con otra numeración, la posición antigua no vale.
    wire.0.borrow_mut().validity = 8;
    let stale = page(&mut live, INBOX, &all, Start::After(position));
    assert_eq!(stale.err().map(Fault::message), Some(STALE));
    let again = ask(&mut live, &all, Start::Again(position));
    assert!(again.kept.is_empty() && again.letters.len() == 50 && again.more);
}

#[test]
fn refreshing_updates_what_was_already_loaded() {
    let (wire, mut live, _) = mailbox(130);
    let all = Filter::default();
    let first = ask(&mut live, &all, Start::Newest);
    let second = ask(&mut live, &all, Start::After(first.position.unwrap()));
    {
        let mut server = wire.0.borrow_mut();
        server.mail.retain(|m| m.0 != 500);
        server.mail.iter_mut().find(|m| m.0 == 400).unwrap().1 = true;
        server.mail.push((1310, false, true, "nuevo".into()));
    }
    let again = ask(&mut live, &all, Start::Again(second.position.unwrap()));
    assert_eq!(uids(&again)[0], 1310);
    assert!(again.letters[0].starred);
    let kept: Vec<u32> = again.kept.iter().map(|status| status.id.uid).collect();
    assert!(kept.contains(&310) && !kept.contains(&500) && !kept.contains(&300));
    assert_eq!(again.letters.len() + again.kept.len(), 100);
    assert!(!again.kept.iter().find(|s| s.id.uid == 400).unwrap().unread);
    // La página siguiente sigue justo debajo de lo ya cargado.
    let third = ask(&mut live, &all, Start::After(again.position.unwrap()));
    assert_eq!(
        (uids(&third)[0], uids(&third)[29], third.more),
        (300, 10, false)
    );
}

#[test]
fn filters_and_searches_cover_the_whole_folder() {
    let (wire, mut live, seen) = mailbox(130);
    let unread = Filter {
        unread: true,
        ..Default::default()
    };
    let first = ask(&mut live, &unread, Start::Newest);
    assert_eq!(
        (first.total, first.letters.len(), first.more),
        (65, 50, true)
    );
    let rest = ask(&mut live, &unread, Start::After(first.position.unwrap()));
    assert_eq!((rest.letters.len(), rest.more), (15, false));
    assert_eq!(uids(&rest).last(), Some(&20));
    let again = ask(&mut live, &unread, Start::Again(rest.position.unwrap()));
    assert_eq!(
        (again.letters.len(), again.kept.len(), again.more),
        (50, 15, false)
    );

    {
        let mut server = wire.0.borrow_mut();
        server.capability = "IMAP4rev1 X-GM-EXT-1 LITERAL+";
        server.hits = vec![30];
    }
    let text = Filter {
        text: "acta".into(),
        ..Default::default()
    };
    for _ in 0..2 {
        assert_eq!(uids(&ask(&mut live, &text, Start::Newest)), [30]);
    }
    let seen = seen.borrow().clone();
    assert!(seen.contains(&"UID SEARCH X-GM-RAW \"acta\"".to_string()));
    // Lo que sabe hacer el servidor se pregunta una vez por conexión.
    assert_eq!(seen.iter().filter(|cmd| *cmd == "CAPABILITY").count(), 1);

    wire.0.borrow_mut().hits.clear();
    let none = ask(&mut live, &text, Start::Newest);
    assert!(none.letters.is_empty() && !none.more && none.total == 0);
}

#[test]
fn folders_are_listed_with_their_unread_count() {
    let list = "* LIST (\\HasNoChildren) \"/\" \"INBOX\"\r\n\
        * LIST (\\HasChildren \\Noselect) \"/\" \"[Gmail]\"\r\n\
        * LIST (\\HasNoChildren \\Sent) \"/\" \"[Gmail]/Enviados\"\r\n\
        * LIST (\\All \\HasNoChildren) \"/\" \"[Gmail]/Todos\"\r\n\
        * LIST (\\HasNoChildren) \"/\" \"Casa/Facturaci&APM-n\"\r\na2 OK listed\r\n";
    let found = folders::folders(&mut live(&format!(
        "{list}* STATUS \"INBOX\" (UNSEEN 42)\r\na3 OK status\r\n"
    )))
    .map_err(Fault::message)
    .unwrap();
    let shown: Vec<_> = found
        .list
        .iter()
        .map(|f| (f.kind, f.name.as_str()))
        .collect();
    assert_eq!(
        shown,
        [
            (FolderKind::Inbox, "INBOX"),
            (FolderKind::Sent, "[Gmail] / Enviados"),
            (FolderKind::All, "[Gmail] / Todos"),
            (FolderKind::Other, "Casa / Facturación"),
        ]
    );
    assert_eq!(found.list[3].path, "Casa/Facturaci&APM-n");
    assert_eq!(found.unread, Some(42));
    // Sin contador, la lista sigue sirviendo.
    let denied = folders::folders(&mut live(&format!("{list}a3 NO denied\r\n")))
        .map_err(Fault::message)
        .unwrap();
    assert_eq!((denied.list.len(), denied.unread), (4, None));
}

#[test]
fn a_message_is_only_looked_up_in_its_own_folder() {
    let raw = "Subject: Hola\r\n\r\nHola";
    let response = format!(
        "* 1 EXISTS\r\n* OK [UIDVALIDITY 25] ok\r\na2 OK selected\r\n* 1 FETCH (UID 103 FLAGS () RFC822.SIZE {} BODY[] {{{}}}\r\n{raw})\r\na3 OK fetched\r\n",
        raw.len(),
        raw.len()
    );
    let mut other = live(&response);
    other.selected = Some(Selected {
        mailbox: INBOX.into(),
        writable: true,
        validity: 25,
    });
    read_message(&mut other, "Trabajo", ID)
        .map_err(Fault::message)
        .unwrap();
    assert_eq!(other.selected.unwrap().mailbox, "Trabajo");
    for bad in ["", "a\r\nb"] {
        assert!(check_mailbox(bad).is_err());
    }
}

#[test]
fn the_list_asks_for_the_sender_by_name_not_by_position() {
    // Un mensaje real de Gmail puede llevar 10 KiB de firmas y saltos antes de `From`.
    let raw = "From: Taller =?utf-8?Q?Garc=C3=ADa?= <taller@example.org>\r\nTo: Ana <ana@example.org>\r\nSubject: Tu coche\r\n\r\nYa est\u{e1} listo";
    let (_, mut live, seen) = mailbox(3);
    assert_eq!(snapshot(&mut live).unwrap().len(), 3);
    let asked = seen.borrow().join("\n");
    assert!(asked.contains("BODY.PEEK[HEADER.FIELDS (FROM TO REPLY-TO SUBJECT "));
    assert!(asked.contains("BODY.PEEK[TEXT]<0."));
    assert!(!asked.contains("BODY.PEEK[]"));

    let letter = fetch_one(raw);
    assert_eq!(letter.name, "Taller García");
    assert_eq!(letter.address, "taller@example.org");
    assert_eq!(letter.to_address, "ana@example.org");
    assert_eq!(letter.preview, "Ya está listo");
    // Sin texto, el servidor puede contestar NIL.
    let response = format!(
        "{SELECT}* 1 FETCH (UID 103 RFC822.SIZE 9 BODY[HEADER.FIELDS (\"FROM\")] {{23}}\r\nFrom: a@example.org\r\n\r\n BODY[TEXT]<0> NIL)\r\na3 OK fetched\r\n"
    );
    let letter = snapshot(&mut self::live(&response)).unwrap().pop();
    assert_eq!(letter.unwrap().address, "a@example.org");
}

#[test]
fn previews_skip_styles_and_invisible_padding() {
    let raw = "Subject: Oferta\r\nContent-Type: text/html; charset=utf-8\r\n\r\n<html><head><style>.a{color:red}</style></head><body><div style=\"display:none\">Solo hoy&#847;&zwnj;&nbsp;&#847;&zwnj;&nbsp;\u{ad}\u{200b}</div><p>Rebajas</p></body></html>";
    assert_eq!(fetch_one(raw).preview, "Solo hoy Rebajas");
    let raw = "Subject: x\r\n\r\nVer en la web ( https://clics.example/a/b?c=d ) o http:// sin más";
    assert_eq!(
        fetch_one(raw).preview,
        "Ver en la web ( clics.example ) o http:// sin más"
    );
}

fn read_one(raw: &str) -> Result<crate::Content> {
    let response = format!(
        "* 1 FETCH (UID 103 FLAGS () RFC822.SIZE {} BODY[] {{{}}}\r\n{raw})\r\na2 OK fetched\r\n",
        raw.len(),
        raw.len()
    );
    let mut mailbox = live(&response);
    mailbox.selected = Some(Selected {
        mailbox: INBOX.into(),
        writable: false,
        validity: 25,
    });
    read_message(&mut mailbox, INBOX, ID)
        .map(|letter| letter.content.unwrap())
        .map_err(Fault::message)
}

#[test]
fn html_messages_keep_their_text_and_know_their_own_images() {
    let raw = "Subject: Factura\r\nMIME-Version: 1.0\r\nContent-Type: multipart/mixed; boundary=m\r\n\r\n\
        --m\r\nContent-Type: multipart/related; boundary=r\r\n\r\n\
        --r\r\nContent-Type: multipart/alternative; boundary=a\r\n\r\n\
        --a\r\nContent-Type: text/plain; charset=utf-8\r\n\r\nTotal: 20 \u{20ac}\r\n\
        --a\r\nContent-Type: text/html; charset=utf-8\r\n\r\n<p>Total: <b>20 \u{20ac}</b></p><img src=\"cid:logo@x\">\r\n--a--\r\n\
        --r\r\nContent-Type: image/png; name=logo.png\r\nContent-ID: <logo@x>\r\nContent-Disposition: inline\r\nContent-Transfer-Encoding: base64\r\n\r\niVBORw0KGgo=\r\n--r--\r\n\
        --m\r\nContent-Type: application/pdf; name=factura.pdf\r\nContent-Disposition: attachment\r\n\r\n%PDF\r\n--m--\r\n";
    let content = read_one(raw).unwrap();
    assert_eq!(content.text.trim(), "Total: 20 €");
    let html = content.html.unwrap();
    let names: Vec<&str> = content.files.iter().map(|f| f.name.as_str()).collect();
    let logo = names.iter().position(|name| *name == "logo.png").unwrap();
    assert_eq!(names.len(), 2);
    assert!(names.contains(&"factura.pdf"));
    assert_eq!(html.images.iter().copied().collect::<Vec<_>>(), [logo]);
    assert_eq!(
        html.markup(false).trim(),
        format!("<p>Total: <b>20 €</b></p><img src=\"imagen/{logo}\">")
    );
    assert!(!html.styled && !html.remote);
}

#[test]
fn photos_between_texts_are_shown_and_can_be_saved() {
    let mixed = |kind: &str, text: &str| {
        format!("Subject: Fotos\r\nMIME-Version: 1.0\r\nContent-Type: multipart/mixed; boundary=m\r\n\r\n\
        --m\r\nContent-Type: {kind}\r\n\r\n{text}\r\n\
        --m\r\nContent-Type: image/jpeg; name=playa.jpg\r\nContent-Disposition: inline; filename=playa.jpg\r\n\r\nJFIF\r\n\
        --m\r\nContent-Type: {kind}\r\n\r\nUn beso\r\n--m--\r\n")
    };
    let content = read_one(&mixed("text/html", "<p>Mira</p>")).unwrap();
    assert_eq!(content.files.len(), 1);
    assert_eq!(content.files[0].name, "playa.jpg");
    let html = content.html.unwrap();
    assert!(html.images.contains(&0));
    let markup = html.markup(false);
    let at = |needle: &str| markup.find(needle).unwrap();
    assert!(at("Mira") < at("imagen/0") && at("imagen/0") < at("Un beso"));

    // Sin HTML se lee como texto y la foto queda como adjunto.
    let content = read_one(&mixed("text/plain", "Mira")).unwrap();
    assert!(content.html.is_none());
    assert_eq!(content.files.len(), 1);
}

#[test]
fn only_real_attachments_count_towards_the_limit() {
    let message = |disposition: &str, linked: bool| {
        let mut raw = String::from("Subject: x\r\nMIME-Version: 1.0\r\nContent-Type: multipart/related; boundary=r\r\n\r\n--r\r\nContent-Type: text/html\r\n\r\n");
        for i in 0..40 {
            if linked {
                raw.push_str(&format!("<img src=\"cid:i{i}@x\">"));
            }
        }
        for i in 0..40 {
            raw.push_str(&format!("\r\n--r\r\nContent-Type: image/png; name=i{i}.png\r\nContent-ID: <i{i}@x>\r\nContent-Disposition: {disposition}\r\n\r\nPNG"));
        }
        raw + "\r\n--r--\r\n"
    };
    let content = read_one(&message("inline", true)).unwrap();
    assert_eq!(
        (content.files.len(), content.html.unwrap().images.len()),
        (40, 40)
    );
    assert!(read_one(&message("attachment", false)).is_err());
}
