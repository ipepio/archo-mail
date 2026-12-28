# 0022 — Correo multiplataforma con Tauri

**Estado:** este repositorio contiene el cliente elegido para Linux, Windows y macOS. Implementación parcial (alta y gestión de cuentas). Sustituye la sección «Otras plataformas» de [0021 en Archo](https://github.com/ipepio/archo/blob/main/docs/decisions/0021-correo.md), que documenta el cliente GTK en desuso.

## Contexto y decisión

El 28 de diciembre de 2026 se eligió un núcleo en Rust y una interfaz web sobre Tauri, conociendo el coste medido en 0021: más memoria y procesos en Linux que GTK. [Archo Mail](../../README.md) usa Vue 3 y TypeScript. Las nuevas funciones de interfaz se desarrollan solo aquí; la lógica compartida sigue en `archo-post`.

`shell/archo-mail` (GTK4) queda en desuso. Se conservan su código, pruebas y lanzador por compatibilidad. Antes de retirarlo hay que cubrir lectura, redacción, IA y preferencias en este cliente, comprobar el manejo de `mailto:` y definir cómo conservar los perfiles existentes. Separar los repositorios no migra datos ni cambia asociaciones.

Es la única excepción a «GTK4 para las interfaces». No autoriza a rehacer otras aplicaciones de Archo con motor web.

## Límites

- **Workspace propio.** Desde la separación, `src-tauri` y `crates/archo-post` comparten un lockfile y las pruebas IMAP/SMTP viven aquí. No se publica el núcleo como otro producto: el único consumidor externo es el cliente GTK heredado, que fija una revisión Git sin `vault`.
- **Una sola paleta.** Vite traduce `tokens.css` y `tokens-light.css` del paquete versionado `@archo/design-tokens` a variables CSS al compilar. El paquete se obtiene del subdirectorio `design/` de Archo por revisión Git, sin depender de un directorio vecino ni necesitar un registro adicional. Para actualizarlo cambia la revisión y el lock de pnpm juntos y prueba ambos modos. No se copian colores. El acento personalizado y el modo propio de Archo todavía no se aplican: se sigue el modo claro u oscuro del sistema.
- **La vista no decide.** Solo puede invocar los comandos de [lib.rs](../../src-tauri/src/lib.rs); no tiene permisos de Tauri para archivos, procesos ni red. La CSP bloquea recursos externos y estilos o código en línea. Ningún comando devuelve secretos ni acepta direcciones web de la vista.

## Alta de cuentas

- La dirección basta para elegir el camino. Los dominios conocidos no usan la red. Para el resto se consulta la base pública de Thunderbird **enviando solo el dominio**. Si no hay respuesta, queda la configuración manual.
- Google y Microsoft: navegador del sistema, código de autorización con PKCE y redirección al bucle local ([RFC 8252](https://www.rfc-editor.org/rfc/rfc8252)). Nunca una vista web incrustada: la contraseña no pasa por la app. Identificador en `oauth.json`, fuera del repositorio.
- El token de acceso vive en memoria y se renueva al usarlo. Una caída de red no obliga a volver a entrar; una revocación sí.
- iCloud, Yahoo, Zoho y Fastmail: contraseña de aplicación con enlace a la página oficial. Apple ofrece [autorización con cuenta de Apple](https://support.apple.com/en-us/121539) a apps compatibles, pero no se ha encontrado un registro abierto. Proton: Bridge.
- Recibir y enviar se comprueban por separado. Que falle el envío no impide añadir la cuenta: se avisa.

## Secretos

`archo-post` incorpora la función opcional `vault`, con `keyring` sobre Secret Service, Llavero o Credenciales de Windows. `archo-mail` no la activa. Sin almacén, la sesión dura hasta cerrar la app; **no hay alternativa en archivo**.

Archo no instala hoy ningún Secret Service, así que en el escritorio la sesión no se conserva. Elegir uno (`gnome-keyring` o KWallet) afecta a PAM y al desbloqueo al entrar: queda pendiente y necesita su propia decisión.

## Alternativas

- Dos aplicaciones, GTK en Archo y Tauri fuera: menos memoria en Linux, pero cada cambio visual se hace dos veces. Descartada por el usuario.
- API de Gmail y Microsoft Graph en lugar de IMAP/SMTP: dos clientes más. Queda como salida si la verificación de Google [exige permisos menores](https://support.google.com/cloud/answer/13463817?hl=en) o si Microsoft bloquea SMTP en cuentas nuevas.

## Comprobación

28 de diciembre de 2026, en un labwc headless con D-Bus, HOME y runtime propios, servidor IMAP/SMTP ficticio con TLS y navegador simulado:

- Alta manual con clave rechazada y reintento, comprobación de envío, reinicio, recuperación de la sesión y retirada de la cuenta, con `gnome-keyring` aislado y sin almacén. Ninguna clave en archivos.
- Google con un registro ficticio: dirección de autorización, cancelación y permiso rechazado. El canje y la renovación de tokens solo se han probado con un servidor local en `cargo test -p archo-post oauth`.
- Vistas en claro y oscuro a 1040 × 720, y en oscuro a 380 × 480, sin desbordes. Binario final con la CSP estricta.
- Coste en release con la pantalla de alta: 306 MiB de PSS en tres procesos con NVIDIA; 161 MiB con `WEBKIT_DISABLE_DMABUF_RENDERER=1`. La diferencia es la aceleración gráfica de WebKit. No se desactiva por defecto.

**Sin probar:** cuentas y registros reales de Google o Microsoft, Windows, macOS, lector de pantalla y otras escalas.
