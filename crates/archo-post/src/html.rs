//! Limpieza del HTML de un mensaje: solo sale lo que está en las listas de este archivo.
//!
//! Es una de tres barreras. La vista lo muestra además en un marco sin scripts y con una CSP
//! propia. Aquí se quita lo que esas dos no cubren (`<link>` puede resolver nombres sin
//! descargar nada) y se sustituyen enlaces e imágenes por referencias que decide Rust.
use html5ever::tendril::StrTendril;
use html5ever::tokenizer::states::RawKind;
use html5ever::tokenizer::{
    BufferQueue, Tag, TagKind, Token, TokenSink, TokenSinkResult, Tokenizer, TokenizerOpts,
};
use std::cell::RefCell;
use std::collections::BTreeSet;

/// Tope del HTML que se interpreta. El resto se corta con un aviso.
const MAX_HTML: usize = 2 * 1024 * 1024;
const MAX_LINKS: usize = 2000;
const MAX_LINK: usize = 4096;
const CUT: &str = "<p>[Mensaje recortado por tamaño]</p>";
/// Atributo que guarda la dirección de una imagen remota mientras no se pide verla.
const REMOTE: &str = " data-remota=\"";

const TAGS: &[&str] = &[
    "a",
    "abbr",
    "acronym",
    "address",
    "area",
    "article",
    "aside",
    "b",
    "bdi",
    "bdo",
    "big",
    "blockquote",
    "br",
    "caption",
    "center",
    "cite",
    "code",
    "col",
    "colgroup",
    "dd",
    "del",
    "details",
    "dfn",
    "dir",
    "div",
    "dl",
    "dt",
    "em",
    "figcaption",
    "figure",
    "font",
    "footer",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "header",
    "hr",
    "i",
    "img",
    "ins",
    "kbd",
    "li",
    "main",
    "map",
    "mark",
    "menu",
    "nav",
    "ol",
    "p",
    "pre",
    "q",
    "s",
    "samp",
    "section",
    "small",
    "span",
    "strike",
    "strong",
    "sub",
    "summary",
    "sup",
    "table",
    "tbody",
    "td",
    "tfoot",
    "th",
    "thead",
    "time",
    "tr",
    "tt",
    "u",
    "ul",
    "var",
    "wbr",
];
const VOID: &[&str] = &["area", "br", "col", "hr", "img", "wbr"];
/// `href`, `src`, `background` y `title` tienen su propio camino.
const ATTRIBUTES: &[&str] = &[
    "align",
    "alt",
    "bgcolor",
    "border",
    "cellpadding",
    "cellspacing",
    "class",
    "color",
    "cols",
    "colspan",
    "coords",
    "dir",
    "face",
    "height",
    "hspace",
    "id",
    "lang",
    "name",
    "noshade",
    "nowrap",
    "role",
    "rowspan",
    "scope",
    "shape",
    "size",
    "span",
    "start",
    "style",
    "type",
    "usemap",
    "valign",
    "value",
    "vspace",
    "width",
];

/// Adónde lleva un enlace del mensaje.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Link {
    /// Dirección `http` o `https` con servidor y sin credenciales.
    Web(String),
    Mail {
        to: String,
        subject: String,
        text: String,
    },
}

/// Mensaje HTML ya limpio. Sus enlaces son `enlace/N` y sus imágenes propias `imagen/N`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Html {
    markup: String,
    body: String,
    pub links: Vec<Link>,
    /// Posiciones, en los archivos del mensaje, de las imágenes que se ven dentro del texto.
    pub images: BTreeSet<usize>,
    /// Hay imágenes que habría que pedir a otro servidor.
    pub remote: bool,
    /// El mensaje elige colores: supone papel blanco y no se le puede cambiar el fondo.
    pub styled: bool,
}

impl Html {
    /// Atributos de `<body>`, ya escapados.
    pub fn body_attributes(&self) -> &str {
        &self.body
    }

    /// Contenido de `<body>`. Las imágenes remotas solo llevan dirección si se piden.
    pub fn markup(&self, remote_images: bool) -> String {
        if remote_images {
            self.markup.replace(REMOTE, " src=\"")
        } else {
            self.markup.clone()
        }
    }

    pub fn size(&self) -> usize {
        self.markup.len() + self.body.len()
    }
}

/// Trozos del cuerpo, en orden.
pub enum Part<'a> {
    Html(&'a str),
    Text(&'a str),
    /// Imagen entre dos trozos de texto, por su posición en los archivos.
    Image(usize),
}

/// Junta los trozos en un documento limpio. `ids`: identificador de contenido y posición de cada archivo que lo tenga.
pub fn clean(parts: &[Part<'_>], ids: &[(String, usize)]) -> Html {
    let mut state = State {
        ids,
        html: Html::default(),
        skip: None,
        style: None,
    };
    let mut left = MAX_HTML;
    for part in parts {
        let (Part::Html(source) | Part::Text(source)) = part else {
            if let Part::Image(index) = part {
                state.html.images.insert(*index);
                let tag = format!("<p><img src=\"imagen/{index}\" alt=\"\"></p>");
                state.html.markup.push_str(&tag);
            }
            continue;
        };
        let end = source.floor_char_boundary(left.min(source.len()));
        let source_cut = &source[..end];
        if matches!(part, Part::Html(_)) {
            state = tokenize(source_cut, state);
        } else {
            let out = &mut state.html.markup;
            out.push_str("<div style=\"white-space:pre-wrap\">");
            escape(source_cut, out);
            out.push_str("</div>");
        }
        left -= end;
        if end < source.len() {
            state.html.markup.push_str(CUT);
            break;
        }
    }
    state.html
}

fn tokenize<'a>(source: &str, state: State<'a>) -> State<'a> {
    let input = BufferQueue::default();
    input.push_back(StrTendril::from_slice(source));
    let tokenizer = Tokenizer::new(Sink(RefCell::new(state)), TokenizerOpts::default());
    // Sin scripts que ejecutar, el analizador no se detiene hasta acabar la entrada.
    let _ = tokenizer.feed(&input);
    tokenizer.end();
    let mut state = tokenizer.sink.0.into_inner();
    state.skip = None;
    state.close_style();
    state
}

struct Sink<'a>(RefCell<State<'a>>);

impl TokenSink for Sink<'_> {
    type Handle = ();

    fn process_token(&self, token: Token, _line: u64) -> TokenSinkResult<()> {
        let mut state = self.0.borrow_mut();
        match token {
            Token::TagToken(tag) if tag.kind == TagKind::StartTag => return state.start(&tag),
            Token::TagToken(tag) => state.end(&tag.name),
            Token::CharacterTokens(text) => state.text(&text),
            _ => {}
        }
        TokenSinkResult::Continue
    }
}

struct State<'a> {
    ids: &'a [(String, usize)],
    html: Html,
    /// Elemento que se descarta con todo su contenido, y cuántos iguales hay abiertos.
    skip: Option<(String, u32)>,
    style: Option<String>,
}

impl State<'_> {
    fn text(&mut self, text: &str) {
        if self.skip.is_some() {
            return;
        }
        match &mut self.style {
            Some(css) => css.push_str(text),
            None => escape(text, &mut self.html.markup),
        }
    }

    fn start(&mut self, tag: &Tag) -> TokenSinkResult<()> {
        let name: &str = &tag.name;
        if let Some((skipped, depth)) = &mut self.skip {
            if skipped == name && !tag.self_closing {
                *depth += 1;
            }
            return TokenSinkResult::Continue;
        }
        // El contenido de estos elementos no son etiquetas: hay que decírselo al analizador.
        let raw = match name {
            "script" => Some(RawKind::ScriptData),
            "title" | "textarea" => Some(RawKind::Rcdata),
            "iframe" | "noembed" | "noframes" | "xmp" => Some(RawKind::Rawtext),
            _ => None,
        };
        if let Some(kind) = raw {
            self.skip = Some((name.into(), 1));
            return TokenSinkResult::RawData(kind);
        }
        match name {
            "style" => {
                self.style = Some(String::new());
                let media = attribute(tag, "media").unwrap_or_default();
                self.html.markup.push_str("<style media=\"");
                escape(media, &mut self.html.markup);
                self.html.markup.push_str("\">");
                return TokenSinkResult::RawData(RawKind::Rawtext);
            }
            "svg" | "math" | "template" | "select" if !tag.self_closing => {
                self.skip = Some((name.into(), 1));
            }
            "body" if self.html.body.is_empty() => {
                let mut out = String::new();
                self.attributes(tag, &mut out);
                self.html.body = out;
            }
            "img" | "image" => self.image(tag),
            _ if TAGS.contains(&name) => {
                let mut out = format!("<{name}");
                self.attributes(tag, &mut out);
                if matches!(name, "a" | "area") {
                    self.link(tag, &mut out);
                } else if let Some(title) = attribute(tag, "title") {
                    push(&mut out, "title", title);
                }
                out.push('>');
                self.html.markup.push_str(&out);
            }
            _ => {}
        }
        TokenSinkResult::Continue
    }

    fn end(&mut self, name: &str) {
        if let Some((skipped, depth)) = &mut self.skip {
            if skipped == name {
                *depth -= 1;
                if *depth == 0 {
                    self.skip = None;
                }
            }
            return;
        }
        if name == "style" {
            self.close_style();
        } else if name == "br" {
            self.html.markup.push_str("<br>");
        } else if TAGS.contains(&name) && !VOID.contains(&name) {
            self.html.markup.push_str("</");
            self.html.markup.push_str(name);
            self.html.markup.push('>');
        }
    }

    fn close_style(&mut self) {
        let Some(css) = self.style.take() else {
            return;
        };
        // El analizador ya cierra en `</style>`: si aún aparece, algo no cuadra y se descarta.
        if !css.to_ascii_lowercase().contains("</style") {
            self.html.styled |= css.contains("color") || css.contains("background");
            self.html.remote |= css_loads(&css);
            self.html.markup.push_str(&css);
        }
        self.html.markup.push_str("</style>");
    }

    fn attributes(&mut self, tag: &Tag, out: &mut String) {
        for attr in &tag.attrs {
            let name: &str = &attr.name.local;
            let value: &str = &attr.value;
            if name == "background" {
                self.html.styled = true;
                if let Some((url, remote)) = self.source(value) {
                    self.html.remote |= remote;
                    push(out, name, &url);
                }
            } else if ATTRIBUTES.contains(&name) {
                match name {
                    "bgcolor" | "color" => self.html.styled = true,
                    "style" => {
                        self.html.styled |= paints(value);
                        self.html.remote |= css_loads(value);
                    }
                    _ => {}
                }
                push(out, name, value);
            }
        }
    }

    fn image(&mut self, tag: &Tag) {
        // Un píxel invisible solo sirve para saber que se ha abierto el mensaje.
        let tiny = |name| {
            attribute(tag, name)
                .and_then(|v| v.trim().trim_end_matches("px").parse::<u32>().ok())
                .is_some_and(|size| size <= 1)
        };
        if tiny("width") && tiny("height") {
            return;
        }
        let mut out = String::from("<img");
        self.attributes(tag, &mut out);
        match attribute(tag, "src").and_then(|src| self.source(src)) {
            Some((url, true)) => {
                self.html.remote = true;
                out.push_str(REMOTE);
                escape(&url, &mut out);
                out.push('"');
            }
            Some((url, false)) => push(&mut out, "src", &url),
            None => {}
        }
        if let Some(title) = attribute(tag, "title") {
            push(&mut out, "title", title);
        }
        out.push('>');
        self.html.markup.push_str(&out);
    }

    /// Dirección con la que se pide una imagen, y si está en otro servidor.
    fn source(&mut self, raw: &str) -> Option<(String, bool)> {
        let raw = raw.trim();
        if let Some(id) = strip_scheme(raw, "cid:") {
            let id = percent_encoding::percent_decode_str(id).decode_utf8_lossy();
            let id = id.trim_matches(['<', '>']);
            let index = self
                .ids
                .iter()
                .find(|(known, _)| known.eq_ignore_ascii_case(id))?
                .1;
            self.html.images.insert(index);
            return Some((format!("imagen/{index}"), false));
        }
        if strip_scheme(raw, "data:image/").is_some() {
            return Some((raw.into(), false));
        }
        web(raw).map(|url| (url, true))
    }

    /// La dirección real va en `title`: es la única forma de verla antes de pulsar.
    fn link(&mut self, tag: &Tag, out: &mut String) {
        let Some(raw) = attribute(tag, "href").map(str::trim) else {
            return;
        };
        if let Some(anchor) = raw.strip_prefix('#') {
            push(out, "href", &format!("#{anchor}"));
            return;
        }
        if self.html.links.len() >= MAX_LINKS {
            return;
        }
        let (link, shown) = if strip_scheme(raw, "mailto:").is_some() {
            let Ok(draft) = super::Letter::mailto(raw) else {
                return;
            };
            let shown = format!("Escribir a {}", draft.address);
            let link = Link::Mail {
                to: draft.address,
                subject: draft.subject,
                text: draft.content.unwrap_or_default().text,
            };
            (link, shown)
        } else {
            let Some(url) = web(raw) else {
                return;
            };
            let shown = match url.char_indices().nth(300) {
                Some((cut, _)) => format!("{}…", &url[..cut]),
                None => url.clone(),
            };
            (Link::Web(url), shown)
        };
        push(out, "href", &format!("enlace/{}", self.html.links.len()));
        push(out, "title", &shown);
        self.html.links.push(link);
    }
}

fn attribute<'t>(tag: &'t Tag, name: &str) -> Option<&'t str> {
    tag.attrs
        .iter()
        .find(|attr| &*attr.name.local == name)
        .map(|attr| &*attr.value)
}

fn push(out: &mut String, name: &str, value: &str) {
    out.push(' ');
    out.push_str(name);
    out.push_str("=\"");
    escape(value, out);
    out.push('"');
}

/// Escapa también las comillas en el texto: así `REMOTE` no puede aparecer escrito en él.
fn escape(text: &str, out: &mut String) {
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\0' => {}
            c => out.push(c),
        }
    }
}

fn strip_scheme<'a>(value: &'a str, scheme: &str) -> Option<&'a str> {
    let start = value.get(..scheme.len())?;
    start
        .eq_ignore_ascii_case(scheme)
        .then(|| &value[scheme.len()..])
}

fn web(raw: &str) -> Option<String> {
    let complete;
    let raw = if raw.starts_with("//") {
        complete = format!("https:{raw}");
        &complete
    } else if strip_scheme(raw, "www.").is_some() {
        complete = format!("https://{raw}");
        &complete
    } else {
        raw
    };
    let url = url::Url::parse(raw).ok()?;
    let plain = matches!(url.scheme(), "http" | "https")
        && url.host_str().is_some_and(|host| !host.is_empty())
        && url.username().is_empty()
        && url.password().is_none();
    (plain && url.as_str().len() <= MAX_LINK).then(|| url.into())
}

/// ¿Fija el color del texto o del fondo? Un borde gris en una cita no cuenta.
fn paints(style: &str) -> bool {
    style.split(';').any(|rule| {
        let name = rule.split(':').next().unwrap_or_default().trim();
        [
            "color",
            "background",
            "background-color",
            "background-image",
        ]
        .iter()
        .any(|known| name.eq_ignore_ascii_case(known))
    })
}

/// ¿Pide alguna imagen a otro servidor? Las letras y hojas externas no se cargan nunca.
fn css_loads(css: &str) -> bool {
    let css = css.to_ascii_lowercase();
    css.match_indices("url(").any(|(at, _)| {
        let target = css[at + 4..].trim_start_matches([' ', '\t', '\r', '\n', '"', '\'']);
        let before = &css[..at];
        let font = before
            .rfind("@font-face")
            .is_some_and(|start| !before[start..].contains('}'));
        let import = before.trim_end().ends_with("@import");
        !font
            && !import
            && ["http:", "https:", "//"]
                .iter()
                .any(|scheme| target.starts_with(scheme))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one(source: &str) -> Html {
        clean(&[Part::Html(source)], &[("logo@x".into(), 2)])
    }

    #[test]
    fn keeps_the_layout_of_a_newsletter() {
        let html = one(
            "<!doctype html><html><head><title>No sale</title><style media=\"screen\">.a > b{color:red}</style></head>\
             <body bgcolor=\"#eee\" style=\"margin:0\" onload=\"x()\"><!--[if mso]><p>Outlook</p><![endif]-->\
             <table width=\"600\" cellpadding=\"0\"><tr><td align=\"center\" class=\"a\">Hola &amp; adi&oacute;s<br/></td></tr></table></body></html>",
        );
        assert_eq!(
            html.body_attributes(),
            " bgcolor=\"#eee\" style=\"margin:0\""
        );
        assert_eq!(
            html.markup(false),
            "<style media=\"screen\">.a > b{color:red}</style><table width=\"600\" cellpadding=\"0\"><tr><td align=\"center\" class=\"a\">Hola &amp; adiós<br></td></tr></table>"
        );
        assert!(html.styled && !html.remote);
    }

    #[test]
    fn nothing_active_survives() {
        for hostile in [
            "<script>alert(1)</script>",
            "<SCRIPT src=//m.invalid/x></SCRIPT>",
            "<iframe src=\"https://m.invalid\"><p>dentro</p></iframe>",
            "<link rel=dns-prefetch href=//m.invalid>",
            "<meta http-equiv=refresh content=\"0;url=https://m.invalid\">",
            "<base href=\"https://m.invalid/\">",
            "<svg><script>alert(1)</script><a href=\"javascript:x\">y</a></svg>",
            "<math><mtext><style><img src=x onerror=alert(1)></style></mtext></math>",
            "<template><img src=x onerror=alert(1)></template>",
            "<object data=\"https://m.invalid\"></object><embed src=\"https://m.invalid\">",
            "<textarea><img src=x onerror=alert(1)></textarea>",
            "<noembed><img src=x onerror=alert(1)></noembed>",
            "<form action=\"https://m.invalid\"><input name=clave></form>",
        ] {
            let html = one(hostile);
            assert_eq!(html.markup(true), "", "{hostile}");
            assert!(html.links.is_empty() && !html.remote);
        }
    }

    #[test]
    fn markup_hidden_in_attributes_and_styles_stays_inert() {
        // Quien vuelva a analizar la salida debe encontrar las mismas etiquetas.
        let html = one("<p title='\"><script>x</script>' class=\"a\" onclick=\"x()\">a<b>c</b>&lt;script&gt;</p>");
        assert_eq!(
            html.markup(true),
            "<p class=\"a\" title=\"&quot;&gt;&lt;script&gt;x&lt;/script&gt;\">a<b>c</b>&lt;script&gt;</p>"
        );
        let html = one("<style>a{}</STYLE ><img src=x onerror=alert(1)>");
        assert_eq!(html.markup(true), "<style media=\"\">a{}</style><img>");
        // Una hoja sin cerrar no se come lo que añade la app detrás.
        assert!(one("<style>a{}<p>x").markup(true).ends_with("</style>"));
        assert_eq!(one("<p>x</p><script>abierto").markup(true), "<p>x</p>");
    }

    #[test]
    fn links_become_references_that_show_where_they_go() {
        let html = one(
            "<a href=\"https://example.org/a?b=1&amp;c=2\" title=\"https://banco.example\" target=_blank>uno</a>\
             <a href=\"mailto:ana@example.org?subject=Hola%20Ana\">dos</a><a href=\"#pie\">tres</a>\
             <a href=\"javascript:alert(1)\">cuatro</a><a href=\"https://u:p@example.org\">cinco</a>\
             <a href=\"mensaje://localhost/m1/enlace/0\">seis</a><a href=\"www.example.org\">siete</a>",
        );
        assert_eq!(
            html.markup(false),
            "<a href=\"enlace/0\" title=\"https://example.org/a?b=1&amp;c=2\">uno</a>\
             <a href=\"enlace/1\" title=\"Escribir a ana@example.org\">dos</a><a href=\"#pie\">tres</a>\
             <a>cuatro</a><a>cinco</a><a>seis</a><a href=\"enlace/2\" title=\"https://www.example.org/\">siete</a>"
        );
        assert_eq!(
            html.links,
            [
                Link::Web("https://example.org/a?b=1&c=2".into()),
                Link::Mail {
                    to: "ana@example.org".into(),
                    subject: "Hola Ana".into(),
                    text: String::new()
                },
                Link::Web("https://www.example.org/".into()),
            ]
        );
    }

    #[test]
    fn remote_images_have_no_address_until_asked_for() {
        let html = one(
            "<img src=\"https://img.example/a.png\" alt=\"Oferta\" width=\"300\" srcset=\"https://img.example/b.png 2x\">\
             <img src=\"https://m.invalid/p.gif\" width=1 height=1><img src=\"cid:LOGO@x\"><img src=\"cid:otro\">\
             <img src=\"data:image/png;base64,AA==\"><img src=\"data:text/html,x\"><img src=\"file:///etc/passwd\">\
             <img src=\"mensaje://localhost/m1/imagen/0\">",
        );
        assert!(html.remote);
        assert_eq!(html.images.iter().copied().collect::<Vec<_>>(), [2]);
        assert_eq!(
            html.markup(false),
            "<img alt=\"Oferta\" width=\"300\" data-remota=\"https://img.example/a.png\">\
             <img src=\"imagen/2\"><img><img src=\"data:image/png;base64,AA==\"><img><img><img>"
        );
        assert!(html
            .markup(true)
            .starts_with("<img alt=\"Oferta\" width=\"300\" src=\"https://img.example/a.png\">"));
        // Escribir la marca en el texto no la convierte en imagen.
        let text = one("<p>x data-remota=\"https://m.invalid\"</p>");
        assert_eq!(text.markup(true), text.markup(false));
    }

    #[test]
    fn notices_remote_pictures_and_colours_in_styles() {
        for (source, remote, styled) in [
            (
                "<p style=\"background-image: url( 'https://i.example/a')\">x</p>",
                true,
                true,
            ),
            ("<td background=\"//i.example/a.png\">x</td>", true, true),
            (
                "<style>@font-face{src:url(https://f.example/a)} p{margin:0}</style>",
                false,
                false,
            ),
            (
                "<style>@import url(https://f.example/a.css);</style>",
                false,
                false,
            ),
            (
                "<style>@font-face{src:url(a)} p{background:url(//i.example)}</style>",
                true,
                true,
            ),
            (
                "<blockquote style=\"border-left:1px solid rgb(204,204,204)\">x</blockquote>",
                false,
                false,
            ),
            ("<div dir=\"ltr\">Hola, <b>Ana</b></div>", false, false),
            ("<font color=\"red\">x</font>", false, true),
        ] {
            let html = one(source);
            assert_eq!((html.remote, html.styled), (remote, styled), "{source}");
        }
    }

    #[test]
    fn joins_parts_and_cuts_what_does_not_fit() {
        let html = clean(
            &[
                Part::Html("<p>Mira"),
                Part::Image(1),
                Part::Text("--\nLista <de> correo"),
            ],
            &[],
        );
        assert_eq!(
            html.markup(false),
            "<p>Mira<p><img src=\"imagen/1\" alt=\"\"></p><div style=\"white-space:pre-wrap\">--\nLista &lt;de&gt; correo</div>"
        );
        assert!(html.images.contains(&1));

        let long = format!("<p>{}</p>", "ñ".repeat(MAX_HTML));
        let html = one(&long);
        assert!(html.markup(false).ends_with(CUT));
        assert!(html.size() <= MAX_HTML + CUT.len());
        // Miles de enlaces o de etiquetas anidadas no desbordan nada.
        let many = "<div><a href=\"https://example.org\">x".repeat(5000);
        assert_eq!(one(&many).links.len(), MAX_LINKS);
    }
}
