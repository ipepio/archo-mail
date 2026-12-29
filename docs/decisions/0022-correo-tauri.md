# 0022 — Correo multiplataforma con Tauri

**Estado:** este repositorio contiene el cliente elegido para Linux, Windows y macOS. Implementación parcial (cuentas, lectura, respuesta y envío). Sustituye la sección «Otras plataformas» de [0021 en Archo](https://github.com/ipepio/archo/blob/main/docs/decisions/0021-correo.md), que documenta el cliente GTK en desuso.

## Contexto y decisión

El 28 de diciembre de 2026 se eligió un núcleo en Rust y una interfaz web sobre Tauri, conociendo el coste medido en 0021: más memoria y procesos en Linux que GTK. [Archo Mail](../../README.md) usa Vue 3 y TypeScript. Las nuevas funciones de interfaz se desarrollan solo aquí; la lógica compartida sigue en `archo-post`.

`shell/archo-mail` (GTK4) queda en desuso. Se conservan su código, pruebas y lanzador por compatibilidad. Antes de retirarlo hay que cubrir IA y preferencias en este cliente, comprobar el manejo de `mailto:` y definir cómo conservar los perfiles existentes. Separar los repositorios no migra datos ni cambia asociaciones.

Es la única excepción a «GTK4 para las interfaces». No autoriza a rehacer otras aplicaciones de Archo con motor web.

## Límites

- **Workspace propio.** Desde la separación, `src-tauri` y `crates/archo-post` comparten un lockfile y las pruebas IMAP/SMTP viven aquí. No se publica el núcleo como otro producto: el único consumidor externo es el cliente GTK heredado, que fija una revisión Git sin `vault`.
- **Una sola paleta.** Vite traduce `tokens.css` y `tokens-light.css` del paquete versionado `@archo/design-tokens` a variables CSS al compilar. El paquete se obtiene del subdirectorio `design/` de Archo por revisión Git, sin depender de un directorio vecino ni necesitar un registro adicional. Para actualizarlo cambia la revisión y el lock de pnpm juntos y prueba ambos modos. No se copian colores. El acento personalizado y el modo propio de Archo todavía no se aplican: se sigue el modo claro u oscuro del sistema.
- **La vista no decide.** Solo puede invocar los comandos de [lib.rs](../../src-tauri/src/lib.rs); no tiene permisos de Tauri para archivos, procesos ni red. La CSP bloquea recursos externos y estilos o código en línea; el único marco que admite es el del esquema `mensaje`. Ningún comando devuelve secretos. Los enlaces de un mensaje se validan en Rust (solo `http` y `https`, sin credenciales) y se abren en el navegador. Los archivos se eligen y guardan con diálogos nativos abiertos desde Rust: la vista recibe una ficha, nunca una ruta.

## Alta de cuentas

- La dirección basta para elegir el camino. Los dominios conocidos no usan la red. Para el resto se consulta la base pública de Thunderbird **enviando solo el dominio**. Si no hay respuesta, queda la configuración manual.
- Google y Microsoft: navegador del sistema, código de autorización con PKCE y redirección al bucle local ([RFC 8252](https://www.rfc-editor.org/rfc/rfc8252)). Nunca una vista web incrustada: la contraseña no pasa por la app. Identificador en `oauth.json`, fuera del repositorio.
- A Google se le pide solo `https://mail.google.com/`. Añadir `openid email` mostraba dos pantallas seguidas de acceso. La dirección sale del perfil de Gmail y, si falla, de la que se escribió; IMAP comprueba que coincide con la sesión.
- Google y Microsoft se pueden elegir sin escribir la dirección. Si se escribe y solo cabe el navegador, se abre sin otro botón intermedio.
- El token de acceso vive en memoria y se renueva al usarlo. Una caída de red no obliga a volver a entrar; una revocación sí.
- iCloud, Yahoo, Zoho y Fastmail: contraseña de aplicación con enlace a la página oficial. Apple ofrece [autorización con cuenta de Apple](https://support.apple.com/en-us/121539) a apps compatibles, pero no se ha encontrado un registro abierto. Proton: Bridge.
- Recibir y enviar se comprueban por separado. Que falle el envío no impide añadir la cuenta: se avisa.

## Lectura y envío

- Se listan los campos por su nombre (`HEADER.FIELDS`) y el principio del texto. Pedir los primeros 8 KiB del mensaje, como al principio, dejaba sin remitente ni asunto a los que traen más firmas y saltos que eso.
- Rust conserva por cuenta 12 mensajes o 24 MiB en memoria; la vista, solo el que se lee.
- **Todas las carpetas, por páginas de 50.** La carpeta entera se recorre por número de orden, para no pedir la lista completa de identificadores; si se borra algo entre dos páginas puede repetirse un mensaje, que se descarta, pero no saltarse. Los filtros y búsquedas usan `UID SEARCH`; en Gmail, `X-GM-RAW`.
- El identificador que recibe la vista incluye la carpeta: el del servidor solo es único dentro de ella. Un mismo mensaje de Gmail en Recibidos y en Todo el correo son dos identificadores, y sus marcas se igualan al volver a cada carpeta.
- Actualizar pide la primera página y solo las marcas de lo ya cargado: conserva la posición y quita lo borrado en otro sitio.
- El orden es el de llegada al servidor (`INTERNALDATE`); la cabecera `Date` la escribe el remitente.
- Solo usa la red la cuenta visible. La conexión IMAP se cierra tras 60 segundos sin uso.
- El envío pertenece al borrador, no a su ventana: cerrar el redactor o abrir otro no pierde la respuesta del servidor. Nunca se reintenta solo.
- Los borradores viven en memoria y ligados a su cuenta remitente. Guardarlos exige decidir dónde y con qué protección. Lo enviado en la sesión se muestra junto a la carpeta del servidor hasta que aparece en ella.
- `tauri-plugin-dialog` aporta los diálogos nativos de los tres sistemas. No se le concede ningún permiso a la vista.

## Mensajes con formato

El 29 de diciembre de 2026 se decidió mostrar el HTML: en texto, muchos mensajes no se entienden. El contenido es hostil por definición, así que hay tres barreras independientes:

1. **Limpieza en Rust** ([html.rs](../../crates/archo-post/src/html.rs)): listas cerradas de etiquetas y atributos sobre el analizador `html5ever`, que Tauri ya incluye. Quita también lo que la CSP no cubre, como `<link rel=dns-prefetch>`. No se usa `ammonia` porque descarta los atributos de `<body>` y no permite mostrar el destino de cada enlace; a cambio, las listas y sus pruebas se mantienen aquí.
2. **CSP propia** del documento: sin scripts, formularios, marcos, letras ni hojas externas. Las hojas del propio mensaje sí se aplican, porque solo afectan a su documento.
3. **Marco con `sandbox` vacío**, servido por el esquema `mensaje` ([message.rs](../../src-tauri/src/message.rs)). Es otro origen: no ve la app ni la app a él.

La vista solo recibe la dirección del marco. Consecuencias:

- Un enlace es `enlace/N`: la navegación se cancela y Rust abre en el navegador la dirección que guardó. La ventana no puede cargar ninguna página de la red. «Copiar enlace» del menú de WebKit copia la dirección interna: queda pendiente.
- Las imágenes remotas no llevan dirección hasta que se piden, y la CSP las bloquea aparte. Se piden sin `Referer` y directamente al servidor: quien envía ve la IP. Evitarlo exigiría un servidor intermedio, que esta app no tiene. Los píxeles de 1 × 1 se eliminan siempre.
- Sin scripts no se puede medir el documento: se desplaza en su propio marco y recibe el teclado mientras tiene el foco.
- Un mensaje que fija colores conserva el papel blanco en modo oscuro. Invertirlos rompe logotipos y contrastes.
- Al responder o reenviar se cita el texto, no el HTML.
- En Windows, wry no avisa de la navegación dentro de marcos: los enlaces de estos mensajes no harían nada. Sin probar.

## Secretos

`archo-post` incorpora la función opcional `vault`, con `keyring` sobre Secret Service, Llavero o Credenciales de Windows. `archo-mail` no la activa. Sin almacén, la sesión dura hasta cerrar la app; **no hay alternativa en archivo**.

Tener el servicio no basta: en un sistema recién instalado `gnome-keyring` no tiene ningún depósito predeterminado y guardar falla. Correo pide entonces crearlo; el diálogo y la contraseña son del sistema.

Archo no instala hoy ningún Secret Service, así que en un escritorio nuevo la sesión no se conserva. Elegir uno (`gnome-keyring` o KWallet) afecta a PAM y al desbloqueo al entrar: queda pendiente y necesita su propia decisión.

## Alternativas

- Dos aplicaciones, GTK en Archo y Tauri fuera: menos memoria en Linux, pero cada cambio visual se hace dos veces. Descartada por el usuario.
- API de Gmail y Microsoft Graph en lugar de IMAP/SMTP: dos clientes más. Queda como salida si la verificación de Google [exige permisos menores](https://support.google.com/cloud/answer/13463817?hl=en) o si Microsoft bloquea SMTP en cuentas nuevas.

## Comprobación

28 de diciembre de 2026, en un labwc headless con D-Bus, HOME y runtime propios, servidor IMAP/SMTP ficticio con TLS y navegador simulado:

- Alta manual con clave rechazada y reintento, comprobación de envío, reinicio, recuperación de la sesión y retirada de la cuenta, con `gnome-keyring` aislado y sin almacén. Ninguna clave en archivos.
- Google con un registro ficticio: dirección de autorización, cancelación y permiso rechazado. El canje y la renovación de tokens solo se han probado con un servidor local en `cargo test -p archo-post oauth`.
- Vistas en claro y oscuro a 1040 × 720, y en oscuro a 380 × 480, sin desbordes. Binario final con la CSP estricta.
- Coste en release con la pantalla de alta: 306 MiB de PSS en tres procesos con NVIDIA; 161 MiB con `WEBKIT_DISABLE_DMABUF_RENDERER=1`. La diferencia es la aceleración gráfica de WebKit. No se desactiva por defecto.

- Otros sistemas, solo comprobación de tipos con el compilador oficial 1.100.1: la app completa pasa para `x86_64-pc-windows-msvc`; `archo-post` con `vault` pasa también para `aarch64-apple-darwin`. La app para macOS necesita el SDK de Apple y no se ha podido comprobar desde Linux.

Lectura y envío, el mismo día y con el mismo aislamiento, en la app real:

- Abrir, marcar, destacar, buscar, responder con hilo, reenviar con adjunto, rechazo del servidor con el borrador intacto, y reabrir y descartar borradores. Se comprobaron los mensajes recibidos por el servidor.
- Redactor flotante, redimensionado, minimizado, ampliado y a pantalla completa, con el cursor conservado. Borrador de una cuenta durante el alta de otra y envío en curso con otro borrador abierto: un solo mensaje, con su remitente.
- Vistas en claro a 1040 × 720 y 760 × 560, y en oscuro a 1040 × 720 y 380 × 480. Aviso de cierre y selector de archivos visibles sobre la ventana. Cierre de la conexión a los 60 segundos.
- Binario final (perfil debug) con la CSP estricta: 275 MiB de PSS en tres procesos.

Páginas, carpetas y búsqueda, el 29 de diciembre de 2026, en la app real con el mismo aislamiento y un servidor IMAP ficticio con extensiones de Gmail:

- 730 mensajes de Recibidos recorridos hasta el más antiguo, sin huecos ni repetidos; actualización con uno nuevo y otro borrado; doce carpetas, una con acentos; búsqueda en 1.200 mensajes; lectura desde un resultado.
- Corte del servidor al pedir más y al actualizar: lo cargado sigue visible, con aviso y reintento, y se recupera.
- Vistas en claro a 1040 × 720 y 380 × 480, y en oscuro a 1280 × 694 y 760 × 560, sin desbordes.
- Pantallas de Google comparadas en el navegador hasta la de permiso, sin conceder: con `openid email` aparece una más.

Mensajes con formato y almacén de claves, el mismo día, con la app compilada para producción y su CSP (se añadió permiso para el mando de la prueba), más una pasada en modo desarrollo:

- Boletín, factura con logotipo y PDF, foto entre textos, respuesta citada y mensaje sin remitente, todos con 11 KiB de cabeceras anteriores a `From`.
- Mensaje hostil con scripts, marcos, formularios, refresco, hojas, prerresolución y enlaces trampa: ninguna petición al servidor que las anotaba. Con «Mostrar», solo la imagen visible, sin `Referer`; el píxel, nunca.
- Con ratón y teclado virtuales: enlaces, `mailto:`, rueda, Tab, AvPág y Esc.
- Depósito de claves inexistente: cancelar avisa y la cuenta funciona; aceptar guarda y, al reiniciar, desbloquear recupera la sesión.
- Vistas en claro y oscuro a 1040 × 694 y en claro a 380 × 480, sin desbordes.

**Sin probar:** mensajes reales con formato, la búsqueda con acentos en Gmail, el acceso con un solo permiso hasta el final, cuentas de Microsoft, ejecución en Windows y macOS con esta entrega, elegir o guardar un archivo con el diálogo nativo, pulsar los botones del aviso de cierre, lector de pantalla y otras escalas.
