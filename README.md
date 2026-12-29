# Correo multiplataforma

Cliente en desarrollo para Linux, Windows y macOS. Usa Vue 3 sobre Tauri 2 y el núcleo [archo-post](crates/archo-post/src/lib.rs). Cubre el alta de cuentas, la lectura y búsqueda en todas las carpetas del servidor, las respuestas, los reenvíos y el envío de texto con adjuntos. Faltan IA, preferencias, borradores guardados, mover o borrar mensajes y avisos de correo nuevo. El [cliente GTK heredado](https://github.com/ipepio/archo/tree/main/shell/archo-mail) sigue en Archo; no se importan automáticamente sus perfiles. [Decisión y límites](docs/decisions/0022-correo-tauri.md).

## Compilar y probar

Desde la raíz, con Rust, Node.js con soporte para TypeScript, pnpm 12 y los [prerrequisitos de Tauri 2](https://v2.tauri.app/start/prerequisites/) de la plataforma. En Linux se necesitan WebKitGTK 4.1 y OpenSSL de desarrollo. No hace falta un checkout del escritorio. La primera instalación de pnpm requiere acceso Git al paquete `@archo/design-tokens` de Archo, fijado por revisión y subdirectorio en `package.json` y `pnpm-lock.yaml`.

```bash
pnpm install --frozen-lockfile
pnpm dev            # interfaz con datos de ejemplo, en http://127.0.0.1:5183
pnpm tauri dev      # aplicación completa
pnpm check && pnpm test && pnpm build
cargo build --workspace --locked --all-targets
cargo test --workspace --locked
cargo clippy --workspace --locked --all-targets -- -D warnings
cargo test --locked -p archo-post --no-default-features
python3 tests/mail-fixture.py
```

`src-tauri` y `crates/archo-post` comparten el `Cargo.lock` raíz. La app activa `vault`; el cliente GTK usa el núcleo sin esa opción. El [fixture](tests/mail-fixture.py) usa Python 3, OpenSSL, Cargo con caché local y servidores de bucle local con certificados efímeros. No entrega correo ni necesita cuentas reales. La prueba de almacén de claves requiere un servicio aislado; no la ejecutes contra el llavero personal.

## Uso

- Los mensajes con formato se ven como los diseñó quien los envía, en un marco sin scripts y sin más red que las imágenes que pidas. Los que no eligen colores siguen el modo claro u oscuro.
- **Las imágenes de otros servidores no se cargan hasta que lo pides**, porque avisan a quien envía de que has abierto el mensaje. «Mostrar» vale para ese mensaje durante la sesión; «Mostrar siempre», para todos, y se cambia en «Tus cuentas». Las que vienen dentro del mensaje se ven sin preguntar.
- Un enlace se abre en el navegador; el puntero encima enseña antes su dirección real. Una dirección de correo abre un borrador.
- Al mostrar un mensaje sin leer se marca como leído; «Marcar como no leído» lo deshace.
- El redactor es una ventana flotante que no bloquea la bandeja. Se redimensiona desde su esquina superior izquierda (o con las flechas), se minimiza, se amplía sin tapar la barra lateral y pasa a pantalla completa con F11. Esc vuelve al tamaño anterior o lo cierra guardando el borrador.
- **Los borradores solo duran mientras la app está abierta.** «Borradores del servidor» son los que guardó tu proveedor, solo para leer. Con borradores pendientes, cerrar pide confirmación. Enviados muestra además la carpeta del servidor; que guarde copia de lo que envías depende del proveedor.
- Cada carpeta carga 50 mensajes y pide los siguientes al acercarse al final, hasta el más antiguo. El número junto al título es el total del servidor.
- La búsqueda filtra al instante lo ya cargado y, tras una pausa o con Intro, busca en toda la carpeta. En Gmail admite sus operadores (`from:`, `has:attachment`…). Para buscar en todas, abre «Todo el correo».
- «Sin leer» mira Recibidos; «Destacados», todo el correo si el proveedor tiene esa carpeta.
- Se actualiza con el botón o F5, y al volver a la ventana si ha pasado más de un minuto. No hay avisos en segundo plano.
- Dentro de un mensaje con formato el teclado lo desplaza y los atajos no llegan a la app: un clic fuera los recupera, o Mayús+Tab tras pasar por los enlaces del mensaje.
- Teclado: `j`/`k` o flechas, Intro abre, `r` responde, `f` reenvía, `s` destaca, `u` marca no leído, `c` redacta, `/` busca y Ctrl+Intro envía.

## Registrar la app en Google y Microsoft

Los botones «Continuar con Google» y «Continuar con Microsoft» necesitan un registro propio. Sin él, la app lo indica y no muestra un botón que falle. El registro identifica a la app, no a tu cuenta: sirve para todas las direcciones que añadas.

### Google

1. En [Google Cloud](https://console.cloud.google.com/) crea un proyecto y activa la **Gmail API**.
2. En **Google Auth Platform → Audience** elige **External**. No elijas *Personal*: solo admite la cuenta que crea el proyecto y no se puede cambiar después.
3. En **Data Access** añade el permiso `https://mail.google.com/`.
4. En **Audience** pulsa **Publish app** para dejarla *In production*. Google exige antes una página principal y una política de privacidad públicas en **Branding**; las de esta app están en [web/](web/) y se suben a un dominio propio. Hasta entonces, Google apunta a las de [correo-de-archo](https://github.com/ipepio/correo-de-archo): no lo borres ni lo hagas privado antes de cambiar las direcciones en **Branding**. Si cambia qué datos usa la app, actualiza y publica antes [privacidad.html](web/privacidad.html). Mientras siga en *Testing*, añade cada dirección en **Test users**; la sesión [caduca a los 7 días](https://support.google.com/cloud/answer/15549945?hl=en).
5. En **Clients** crea un cliente de tipo **Desktop app** y copia el identificador y el secreto.

Mientras Google no la verifique, al entrar aparece un aviso de app no verificada (**Avanzado → Ir a…**) y el límite es de [100 usuarios nuevos en total](https://support.google.com/cloud/answer/7454865?hl=en). Quitar el aviso y el límite exige [verificarla](https://support.google.com/cloud/answer/13464321?hl=en). Google no cobra por ello, pero pide:

- una página principal en un **dominio propio** verificado: `github.com` no vale;
- un vídeo del acceso y del uso del permiso;
- justificar `https://mail.google.com/`. Google lo reserva para apps que [borran mensajes definitivamente](https://support.google.com/cloud/answer/13463817?hl=en); si no, puede exigir pasar de IMAP a la API de Gmail.

La [auditoría de seguridad anual](https://developers.google.com/identity/protocols/oauth2/production-readiness/restricted-scope-verification) se exige a las apps que acceden a los datos desde un servidor o a través de él, y esta no lo hace. Otra [página de ayuda](https://support.google.com/cloud/answer/13465431?hl=en) la describe sin esa excepción, y a clientes de escritorio como [Mimestream](https://mimestream.com/blog/casa-verified) (sin servidor propio) y [MailMate](https://lists.freron.com/mailmate/2025-April/018270.html) Google sí se la pidió. MailMate citaba en abril de 2025 entre 540 y 6300 dólares al año. Cuenta con ella antes de empezar.

Para no pasar por estas pantallas, entra con una [contraseña de aplicación](https://support.google.com/accounts/answer/185833?hl=es): exige la verificación en dos pasos, y una organización puede tenerla bloqueada.

La app pide solo ese permiso. Con `openid email`, Google añade otra pantalla de «Iniciar sesión» y parece que se entra dos veces; la dirección se lee del perfil de Gmail.

### Microsoft

Hace falta una [cuenta de Azure con una suscripción activa](https://learn.microsoft.com/en-us/entra/identity-platform/quickstart-register-app); se puede crear gratis.

1. En [Microsoft Entra](https://entra.microsoft.com/) abre **App registrations → New registration**.
2. En los tipos de cuenta elige **Any Entra ID Tenant + Personal Microsoft accounts**.
3. En **Authentication** añade la plataforma **Mobile and desktop applications** con la dirección `http://localhost/` y activa **Allow public client flows**.
4. Copia el **Application (client) ID**. No hace falta secreto.

Cada persona debe activar además IMAP en outlook.com: **Configuración → Correo → Reenvío e IMAP**.

### Dónde se ponen

En `oauth.json`, dentro de la carpeta de configuración de la app (en Linux, `~/.config/org.archo.mail/`):

```json
{
  "google": { "id": "….apps.googleusercontent.com", "secret": "…" },
  "microsoft": { "id": "…" }
}
```

No lo subas al repositorio. En una app de escritorio el secreto de Google [no se considera confidencial](https://developers.google.com/identity/protocols/oauth2/native-app), pero identifica tu proyecto y su cuota.

## Qué se guarda

- `accounts.json`: dirección, proveedor y servidores. Nunca contraseñas ni tokens.
- Contraseña de aplicación o token de renovación: en el almacén del sistema (Secret Service en Linux, Llavero en macOS, Administrador de credenciales en Windows). En Linux, si el servicio funciona pero aún no hay ningún depósito, el sistema ofrece crearlo y pide una contraseña que la app no ve. Si no hay almacén o se cancela, la cuenta funciona hasta cerrar la app y se avisa. No se escribe la clave en un archivo como alternativa.
