# Correo multiplataforma

Este es el cliente de correo en desarrollo para Linux, Windows y macOS. Usa Vue 3 sobre Tauri 2 y el núcleo [archo-post](../../integrations/archo-post/src/lib.rs). Por ahora solo cubre el alta y la gestión de cuentas. El cliente GTK [archo-mail](../../shell/archo-mail/src/main.rs) queda en desuso y se conserva por compatibilidad para leer y escribir. No se importan automáticamente sus perfiles. [Decisión y límites](../../docs/decisions/0022-correo-tauri.md).

```bash
pnpm install
pnpm dev            # interfaz con datos de ejemplo, en http://127.0.0.1:5183
pnpm tauri dev      # aplicación completa
pnpm check && pnpm test && pnpm build
(cd src-tauri && cargo test && cargo clippy --all-targets -- -D warnings)
```

Es un workspace de Cargo aparte: Tauri y WebKitGTK no entran en el `Cargo.lock` del escritorio.

## Registrar la app en Google y Microsoft

Los botones «Continuar con Google» y «Continuar con Microsoft» necesitan un registro propio. Sin él, la app lo indica y no muestra un botón que falle. El registro identifica a la app, no a tu cuenta: sirve para todas las direcciones que añadas.

### Google

1. En [Google Cloud](https://console.cloud.google.com/) crea un proyecto y activa la **Gmail API**.
2. En **Google Auth Platform → Audience** elige **External**. No elijas *Personal*: solo admite la cuenta que crea el proyecto y no se puede cambiar después.
3. En **Data Access** añade el permiso `https://mail.google.com/`.
4. En **Audience** pulsa **Publish app** para dejarla *In production*. En *Testing* la sesión [caduca a los 7 días](https://support.google.com/cloud/answer/15549945?hl=en).
5. En **Clients** crea un cliente de tipo **Desktop app** y copia el identificador y el secreto.

Mientras Google no la verifique, al entrar aparece un aviso de app no verificada (**Avanzado → Ir a…**) y el límite es de [100 usuarios nuevos en total](https://support.google.com/cloud/answer/7454865?hl=en). Para publicarla de verdad hacen falta [verificación](https://support.google.com/cloud/answer/13463817?hl=en) y [auditoría de seguridad anual](https://support.google.com/cloud/answer/13465431?hl=en).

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
- Contraseña de aplicación o token de renovación: en el almacén del sistema (Secret Service en Linux, Llavero en macOS, Administrador de credenciales en Windows). Si no hay almacén, la cuenta funciona hasta cerrar la app y se avisa. No se escribe la clave en un archivo como alternativa.
