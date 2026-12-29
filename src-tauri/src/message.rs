//! El HTML de un mensaje se ve en un marco aparte, servido por el esquema `mensaje`.
//!
//! El documento no ejecuta scripts ni usa la red: lo impiden el marco (`sandbox`), su propia CSP
//! y la limpieza de `archo_post::html`. Las imágenes de otros servidores solo se permiten si la
//! vista lo pide. Pulsar un enlace no navega: se abre en el navegador del sistema.
use archo_post::html::{Html, Link};
use serde::Serialize;
use tauri::http::{header, Response, StatusCode};
use tauri::plugin::{Builder, TauriPlugin};
use tauri::{Manager, Url, Webview, Wry};
use tauri_plugin_opener::OpenerExt;

const SCHEME: &str = "mensaje";
const GONE: &str = "Este mensaje ya no está en memoria. Vuelve a abrirlo desde la lista.";

/// Dirección del documento. En Windows los esquemas propios se sirven como `http://`.
pub fn address(page: u64) -> String {
    if cfg!(any(windows, target_os = "android")) {
        format!("http://{SCHEME}.localhost/{page}/")
    } else {
        format!("{SCHEME}://localhost/{page}/")
    }
}

/// Lo que se puede pedir de un mensaje abierto.
#[derive(Debug, PartialEq, Eq)]
enum Target {
    Document,
    Image(usize),
    Link(usize),
}

fn is_ours(url: &Url) -> bool {
    if cfg!(any(windows, target_os = "android")) {
        url.host_str() == Some("mensaje.localhost")
    } else {
        url.scheme() == SCHEME
    }
}

fn target(url: &Url) -> Option<(u64, Target)> {
    if !is_ours(url) {
        return None;
    }
    let mut parts = url.path_segments()?;
    let page = parts.next()?.parse().ok()?;
    let target = match (parts.next()?, parts.next(), parts.next()) {
        ("", None, None) => Target::Document,
        ("imagen", Some(index), None) => Target::Image(index.parse().ok()?),
        ("enlace", Some(index), None) => Target::Link(index.parse().ok()?),
        _ => return None,
    };
    Some((page, target))
}

/// Cómo quiere verlo quien lee. Los colores salen de los tokens que ya usa la vista.
#[derive(Debug, Default, PartialEq, Eq)]
struct Look {
    images: bool,
    dark: bool,
    /// Ventana estrecha: los mismos márgenes que la cabecera del lector.
    narrow: bool,
    ink: Option<String>,
    link: Option<String>,
    paper: Option<String>,
}

impl Look {
    fn parse(url: &Url) -> Self {
        let mut look = Self::default();
        for (name, value) in url.query_pairs() {
            let colour = || {
                let hex = value.strip_prefix('#')?;
                (hex.len() == 6 && hex.bytes().all(|b| b.is_ascii_hexdigit()))
                    .then(|| value.to_string())
            };
            match &*name {
                "imagenes" => look.images = value == "1",
                "oscuro" => look.dark = value == "1",
                "estrecho" => look.narrow = value == "1",
                "tinta" => look.ink = colour(),
                "enlace" => look.link = colour(),
                "papel" => look.paper = colour(),
                _ => {}
            }
        }
        look
    }
}

fn policy(images: bool) -> String {
    let remote = if images { " https: http:" } else { "" };
    format!(
        "default-src 'none'; style-src 'unsafe-inline'; \
         img-src data: {SCHEME}: http://{SCHEME}.localhost{remote}; \
         base-uri 'none'; form-action 'none'; sandbox"
    )
}

/// Un mensaje sin colores propios se lee como el resto de Correo. Uno que los elige cuenta con
/// papel blanco: cambiarle el fondo dejaría texto oscuro sobre oscuro.
fn document(html: &Html, look: &Look) -> String {
    let themed = !html.styled;
    let pick = |value: &Option<String>, fallback: &str| match value {
        Some(value) if themed => value.clone(),
        _ => fallback.to_string(),
    };
    let scheme = if themed && look.dark { "dark" } else { "light" };
    let ink = pick(&look.ink, "CanvasText");
    let link = pick(&look.link, "LinkText");
    let paper = pick(&look.paper, "Canvas");
    let margin = if look.narrow {
        "14px 16px 20px"
    } else {
        "16px 24px 24px"
    };
    let policy = policy(look.images);
    let attributes = html.body_attributes();
    let markup = html.markup(look.images);
    format!(
        "<!doctype html><html><head><meta charset=\"utf-8\">\
<meta http-equiv=\"Content-Security-Policy\" content=\"{csp}\">\
<meta name=\"referrer\" content=\"no-referrer\">\
<meta name=\"viewport\" content=\"width=device-width\">\
<style>:root{{color-scheme:{scheme};background:{paper}}}\
body{{margin:{margin};color:{ink};font:15px/1.6 system-ui,sans-serif;overflow-wrap:break-word}}\
a:any-link{{color:{link}}}pre{{white-space:pre-wrap}}blockquote{{margin:12px 0;padding-left:12px;\
border-left:2px solid color-mix(in srgb,currentColor 25%,transparent)}}\
img{{max-width:100%}}img[data-remota]{{background:color-mix(in srgb,currentColor 7%,transparent)}}\
@media(max-width:600px){{img{{height:auto!important}}\
table{{max-width:100%!important}}}}</style></head><body{attributes}>{markup}</body></html>",
        // `sandbox` solo vale en la cabecera de la respuesta.
        csp = policy.trim_end_matches("; sandbox"),
    )
}

/// Solo formatos de imagen: cualquier otro archivo del mensaje no se muestra.
pub fn image_type(data: &[u8]) -> Option<&'static str> {
    match data {
        [0x89, b'P', b'N', b'G', ..] => Some("image/png"),
        [0xff, 0xd8, 0xff, ..] => Some("image/jpeg"),
        [b'G', b'I', b'F', b'8', ..] => Some("image/gif"),
        [b'B', b'M', ..] => Some("image/bmp"),
        [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P', ..] => Some("image/webp"),
        [_, _, _, _, b'f', b't', b'y', b'p', b'a', b'v', b'i', b'f', ..] => Some("image/avif"),
        _ => None,
    }
}

fn answer(status: StatusCode, kind: &str, images: bool, body: Vec<u8>) -> Response<Vec<u8>> {
    let mut response = Response::new(body);
    *response.status_mut() = status;
    let headers = [
        (header::CONTENT_TYPE, kind.to_string()),
        (header::CONTENT_SECURITY_POLICY, policy(images)),
        (header::REFERRER_POLICY, "no-referrer".into()),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff".into()),
        (header::CACHE_CONTROL, "no-store".into()),
    ];
    for (name, value) in headers {
        if let Ok(value) = value.parse() {
            response.headers_mut().insert(name, value);
        }
    }
    response
}

fn respond(mail: &crate::mail::Mail, url: &Url) -> Response<Vec<u8>> {
    let look = Look::parse(url);
    match target(url) {
        Some((page, Target::Document)) => {
            if let Some(html) = mail.html(page) {
                let page = document(&html, &look);
                return answer(
                    StatusCode::OK,
                    "text/html; charset=utf-8",
                    look.images,
                    page.into_bytes(),
                );
            }
        }
        Some((page, Target::Image(index))) => {
            if let Some(data) = mail.html_image(page, index) {
                if let Some(kind) = image_type(&data) {
                    return answer(StatusCode::OK, kind, false, data.to_vec());
                }
            }
        }
        // En Linux y macOS el enlace no llega hasta aquí. Donde llegue, no se cambia de página.
        Some((_, Target::Link(_))) => {
            return answer(StatusCode::NO_CONTENT, "text/plain", false, Vec::new());
        }
        None => {}
    }
    answer(
        StatusCode::NOT_FOUND,
        "text/plain; charset=utf-8",
        false,
        GONE.into(),
    )
}

/// Avisos a la vista: es quien tiene el redactor y los mensajes de error.
#[derive(Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
enum Notice<'a> {
    Write {
        to: &'a str,
        subject: &'a str,
        text: &'a str,
    },
    Failed {
        message: &'a str,
    },
}

fn notify(webview: &Webview, notice: &Notice<'_>) {
    if let Ok(detail) = serde_json::to_string(notice) {
        let _ = webview.eval(format!(
            "window.dispatchEvent(new CustomEvent('correo',{{detail:{detail}}}))"
        ));
    }
}

fn follow(webview: &Webview, link: Link) {
    match link {
        Link::Mail { to, subject, text } => notify(
            webview,
            &Notice::Write {
                to: &to,
                subject: &subject,
                text: &text,
            },
        ),
        Link::Web(url) => {
            let webview = webview.clone();
            tauri::async_runtime::spawn_blocking(move || {
                let opened = crate::mail::validate_link(&url).and_then(|url| {
                    webview
                        .opener()
                        .open_url(url.to_string(), None::<&str>)
                        .map_err(|_| {
                            crate::mail::Trouble::from(crate::mail::OPEN_FAILED.to_string())
                        })
                });
                if let Err(trouble) = opened {
                    notify(
                        &webview,
                        &Notice::Failed {
                            message: &trouble.message,
                        },
                    );
                }
            });
        }
    }
}

/// Páginas que puede cargar la ventana o el marco del mensaje. Nada de la red.
fn may_load(url: &Url, dev: Option<&Url>) -> bool {
    match url.scheme() {
        "tauri" | "about" => true,
        "http" | "https" => {
            dev.is_some_and(|dev| dev.origin() == url.origin())
                || (cfg!(windows) && url.host_str() == Some("tauri.localhost"))
        }
        _ => false,
    }
}

fn on_navigation(webview: &Webview, url: &Url) -> bool {
    match target(url) {
        Some((page, Target::Link(index))) => {
            let link = webview.state::<crate::Shared>().mail.html_link(page, index);
            if let Some(link) = link {
                follow(webview, link);
            }
            false
        }
        Some((_, target)) => target == Target::Document,
        None => {
            let config = webview.config();
            let dev = config.build.dev_url.as_ref().filter(|_| tauri::is_dev());
            may_load(url, dev)
        }
    }
}

pub fn plugin() -> TauriPlugin<Wry> {
    Builder::new(SCHEME)
        .register_uri_scheme_protocol(SCHEME, |context, request| {
            let shared = context.app_handle().state::<crate::Shared>();
            match Url::parse(&request.uri().to_string()) {
                Ok(url) => respond(&shared.mail, &url),
                Err(_) => answer(StatusCode::BAD_REQUEST, "text/plain", false, Vec::new()),
            }
        })
        .on_navigation(on_navigation)
        .build()
}

#[cfg(test)]
mod tests {
    use super::*;
    use archo_post::html::{clean, Part};

    fn url(value: &str) -> Url {
        Url::parse(value).unwrap()
    }

    fn html(source: &str) -> Html {
        clean(&[Part::Html(source)], &[])
    }

    #[test]
    fn only_known_parts_of_a_message_can_be_asked_for() {
        let own = |rest: &str| target(&url(&format!("{}{rest}", address(7))));
        assert_eq!(own("?imagenes=1"), Some((7, Target::Document)));
        assert_eq!(own("#pie"), Some((7, Target::Document)));
        assert_eq!(own("imagen/2"), Some((7, Target::Image(2))));
        assert_eq!(own("enlace/3"), Some((7, Target::Link(3))));
        for wrong in ["imagen/", "imagen/-1", "enlace/3/4", "otro/1", "imagen"] {
            assert_eq!(own(wrong), None, "{wrong}");
        }
        assert_eq!(target(&url("https://localhost/7/")), None);
        assert_eq!(target(&url("tauri://localhost/7/")), None);
    }

    #[test]
    fn the_policy_never_allows_scripts_and_images_only_when_asked() {
        for images in [false, true] {
            let policy = policy(images);
            assert!(policy.starts_with("default-src 'none'"));
            assert!(policy.ends_with("; sandbox"));
            assert!(!policy.contains("script-src") && !policy.contains("allow-"));
            assert_eq!(policy.contains("https:"), images);
        }
        let html = html("<img src=\"https://img.example/a.png\">");
        let blocked = document(&html, &Look::default());
        assert!(!blocked.contains(" src=\"https:"));
        let look = Look::parse(&url("mensaje://localhost/1/?imagenes=1"));
        assert!(document(&html, &look).contains(" src=\"https://img.example/a.png\""));
    }

    #[test]
    fn colours_apply_to_plain_messages_and_cannot_carry_styles() {
        let look = Look::parse(&url(
            "mensaje://localhost/1/?oscuro=1&tinta=%23e6edf7&papel=%23252b2f&enlace=red%3B%7D*%7Bdisplay%3Anone",
        ));
        assert_eq!(look.link, None);
        let plain = document(&html("<p>Hola</p>"), &look);
        assert!(plain.contains("color-scheme:dark;background:#252b2f"));
        assert!(plain.contains("color:#e6edf7"));
        let styled = document(&html("<p style=\"color:#111\">Hola</p>"), &look);
        assert!(styled.contains("color-scheme:light;background:Canvas"));
        assert!(!styled.contains("#e6edf7"));
    }

    #[test]
    fn the_window_never_loads_a_page_from_the_network() {
        let dev = url("http://127.0.0.1:5183/");
        assert!(may_load(&url("tauri://localhost/"), None));
        assert!(may_load(&url("about:blank"), None));
        assert!(may_load(&url("http://127.0.0.1:5183/?demo"), Some(&dev)));
        for outside in [
            "https://example.org/",
            "http://127.0.0.1:5184/",
            "file:///etc/passwd",
            "data:text/html,x",
        ] {
            assert!(!may_load(&url(outside), Some(&dev)), "{outside}");
        }
        assert!(!may_load(&dev, None));
    }

    #[test]
    fn only_picture_formats_are_served_as_pictures() {
        assert_eq!(image_type(b"\x89PNG\r\n"), Some("image/png"));
        assert_eq!(image_type(b"RIFF1234WEBPVP8 "), Some("image/webp"));
        for other in [&b"<svg onload=x>"[..], b"%PDF-1.7", b"<html>", b""] {
            assert_eq!(image_type(other), None);
        }
    }

    #[test]
    fn a_message_is_served_while_it_is_open_and_only_its_own_pictures() {
        let mail = crate::mail::Mail::default();
        let png = b"\x89PNG\r\n\x1a\n";
        let ids = [("logo@x".to_string(), 0), ("raro@x".to_string(), 1)];
        let content = archo_post::Content {
            text: "Hola".into(),
            html: Some(clean(
                &[Part::Html("<img src=\"cid:logo@x\"><img src=\"cid:raro@x\"><a href=\"https://example.org\">x</a>")],
                &ids,
            )),
            files: [("logo.png", &png[..]), ("raro.tiff", b"II*"), ("clave.txt", b"privado")]
                .map(|(name, data)| archo_post::Attachment {
                    name: name.into(),
                    data: data.into(),
                })
                .into(),
            message_id: None,
        };
        let body = mail.keep_for_test("ana@example.org", "1.2.3/INBOX", content);
        let frame = body.html.unwrap();
        // Lo que no se puede enseñar dentro sigue ofreciéndose como adjunto.
        assert_eq!(frame.embedded, [body.files[0].token.clone()]);
        let get = |rest: &str| respond(&mail, &url(&format!("{}{rest}", frame.url)));

        let page = get("");
        assert_eq!(page.status(), StatusCode::OK);
        let policy = page.headers()[header::CONTENT_SECURITY_POLICY]
            .to_str()
            .unwrap();
        assert!(policy.contains("sandbox") && !policy.contains("https:"));
        assert_eq!(page.headers()[header::REFERRER_POLICY], "no-referrer");
        let image = get("imagen/0");
        assert_eq!(image.headers()[header::CONTENT_TYPE], "image/png");
        assert_eq!(image.body(), png);
        for missing in ["imagen/1", "imagen/2", "imagen/9"] {
            assert_eq!(get(missing).status(), StatusCode::NOT_FOUND, "{missing}");
        }
        let (number, _) = target(&url(&frame.url)).unwrap();
        assert_eq!(
            mail.html_link(number, 0),
            Some(Link::Web("https://example.org/".into()))
        );
        assert_eq!(mail.html_link(number, 1), None);

        mail.forget_account("ana@example.org");
        assert_eq!(get("").status(), StatusCode::NOT_FOUND);
        assert_eq!(get("imagen/0").status(), StatusCode::NOT_FOUND);
    }
}
