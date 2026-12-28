# Correo multiplataforma

Cliente en desarrollo para Linux, Windows y macOS. Usa Vue 3 sobre Tauri 2 y el núcleo [archo-post](crates/archo-post/src/lib.rs). Por ahora cubre el alta y la gestión de cuentas. El [cliente GTK heredado](https://github.com/ipepio/archo/tree/main/shell/archo-mail) sigue en Archo; no se importan automáticamente sus perfiles. [Decisión y límites](docs/decisions/0022-correo-tauri.md).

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
