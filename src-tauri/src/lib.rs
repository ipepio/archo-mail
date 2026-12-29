//! Puente entre la vista web y archo-post. Los secretos no vuelven nunca a la vista.
mod mail;
mod message;
mod store;

use archo_post::{discover, oauth, vault, Account, Filter, Start, INBOX};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::SystemTime;
use store::{Profile, Provider};
use tauri::{AppHandle, Manager, State};
use tauri_plugin_opener::OpenerExt;

type Reply<T> = Result<T, String>;

const CANCELLED: &str = "Se ha cancelado el inicio de sesión.";

#[derive(Default)]
struct Shared {
    /// Cuentas utilizables en esta ejecución, por correo en minúsculas.
    live: Mutex<HashMap<String, Arc<Account>>>,
    /// Señal del acceso en curso; un acceso nuevo cancela el anterior.
    waiting: Mutex<Arc<AtomicBool>>,
    /// Caché, adjuntos y estado de los comandos de correo.
    mail: mail::Mail,
}

impl Shared {
    fn begin(&self) -> Arc<AtomicBool> {
        let cancel = Arc::new(AtomicBool::new(false));
        std::mem::replace(&mut *lock(&self.waiting), cancel.clone()).store(true, Ordering::Relaxed);
        cancel
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

#[derive(Serialize)]
struct Found {
    name: String,
    access: &'static str,
    imap: String,
    smtp: String,
    starttls: bool,
    help: Option<&'static str>,
}

impl From<discover::Found> for Found {
    fn from(found: discover::Found) -> Self {
        Self {
            name: found.name,
            access: match found.access {
                discover::Access::Google => "google",
                discover::Access::Microsoft => "microsoft",
                discover::Access::AppPassword => "app_password",
                discover::Access::Bridge => "bridge",
                discover::Access::Password => "password",
            },
            imap: found.imap,
            smtp: found.smtp,
            starttls: found.starttls,
            help: found.help,
        }
    }
}

impl From<&Profile> for Found {
    fn from(profile: &Profile) -> Self {
        let known = discover::known(&profile.email);
        Self {
            name: profile.name.clone(),
            access: match (profile.service, known.as_ref().map(|k| k.access)) {
                (Some(Provider::Google), _) => "google",
                (Some(Provider::Microsoft), _) => "microsoft",
                (None, Some(discover::Access::Bridge)) => "bridge",
                (None, Some(_)) => "app_password",
                (None, None) => "password",
            },
            imap: profile.imap.clone(),
            smtp: profile.smtp.clone(),
            starttls: profile.starttls,
            help: known.and_then(|k| k.help),
        }
    }
}

#[derive(Serialize)]
struct Report {
    email: String,
    /// Mensajes que hay en Recibidos.
    messages: u32,
    send: Option<&'static str>,
    remembered: Option<&'static str>,
}

#[derive(Serialize)]
struct Saved {
    email: String,
    provider: String,
    state: &'static str,
    /// Cómo volver a entrar sin preguntar otra vez los servidores.
    found: Found,
}

#[derive(Deserialize)]
struct Manual {
    email: String,
    name: String,
    secret: String,
    imap: String,
    smtp: String,
    starttls: bool,
}

fn folder(app: &AppHandle) -> Reply<PathBuf> {
    app.path()
        .app_config_dir()
        .map_err(|_| "No se encontró la carpeta de configuración.".into())
}

/// La red y el almacén del sistema bloquean: nunca en el hilo de la ventana.
async fn blocking<T: Send + 'static, E: From<String> + Send + 'static>(
    job: impl FnOnce() -> Result<T, E> + Send + 'static,
) -> Result<T, E> {
    tauri::async_runtime::spawn_blocking(job)
        .await
        .map_err(|_| E::from("La operación se interrumpió. Vuelve a intentarlo.".to_string()))?
}

/// Comprueba lectura y envío, y solo entonces recuerda la cuenta.
fn adopt(
    app: &AppHandle,
    account: Account,
    mut profile: Profile,
    secret: Option<&str>,
    cancel: &AtomicBool,
) -> Reply<Report> {
    let inbox = account.page(INBOX, &Filter::default(), Start::Newest).map_err(|error| {
        if profile.service == Some(Provider::Microsoft) && error != oauth::SIGN_IN_AGAIN {
            "Has iniciado sesión, pero Outlook no deja leer el correo desde otras apps. En outlook.com abre Configuración > Correo > Reenvío e IMAP, activa IMAP y vuelve a intentarlo.".to_string()
        } else {
            error.to_string()
        }
    })?;
    let send = account.check_send().err();
    // Quien canceló durante la comprobación no debe encontrarse la cuenta añadida.
    if cancel.load(Ordering::Relaxed) {
        return Err(CANCELLED.into());
    }
    // Después de comprobar: el servidor puede haber cambiado el token de renovación.
    let renewed = account.refresh_token();
    let email = account.email().to_string();
    let remembered = vault::save(&email, renewed.as_deref().or(secret).unwrap_or_default()).err();
    profile.remembered = remembered.is_none();
    store::upsert(&folder(app)?, profile)?;
    let key = email.to_lowercase();
    let shared = app.state::<Shared>();
    if remembered.is_none() {
        if let Some(token) = renewed {
            shared.mail.note_saved(&key, &token);
        }
    }
    lock(&shared.live).insert(key, Arc::new(account));
    Ok(Report {
        email,
        messages: inbox.total,
        send,
        remembered,
    })
}

#[tauri::command]
fn services(app: AppHandle) -> Reply<Vec<Provider>> {
    let dir = folder(&app)?;
    Ok([Provider::Google, Provider::Microsoft]
        .into_iter()
        .filter(|p| store::client(&dir, *p).is_some())
        .collect())
}

#[tauri::command]
async fn discover(email: String) -> Reply<Option<Found>> {
    blocking(move || Ok(discover::lookup(email.trim())?.map(Found::from))).await
}

#[tauri::command]
async fn sign_in(
    app: AppHandle,
    shared: State<'_, Shared>,
    service: Provider,
    email: String,
) -> Reply<Report> {
    let cancel = shared.begin();
    blocking(move || {
        let client = store::client(&folder(&app)?, service)
            .ok_or("Falta registrar Correo en ese proveedor.")?;
        let flow = oauth::Flow::start(service.into(), &client, email.trim())?;
        app.opener()
            .open_url(flow.url(), None::<&str>)
            .map_err(|_| "No se pudo abrir el navegador.")?;
        let grant = flow.finish(&cancel)?;
        let profile = Profile {
            email: grant.email.clone(),
            name: match service {
                Provider::Google => "Google".into(),
                Provider::Microsoft => "Microsoft".into(),
            },
            service: Some(service),
            imap: String::new(),
            smtp: String::new(),
            starttls: false,
            remembered: false,
        };
        let account = Account::signed_in(service.into(), client, grant)?;
        adopt(&app, account, profile, None, &cancel)
    })
    .await
}

#[tauri::command]
fn cancel(shared: State<'_, Shared>) {
    lock(&shared.waiting).store(true, Ordering::Relaxed);
}

#[tauri::command]
async fn connect(app: AppHandle, shared: State<'_, Shared>, account: Manual) -> Reply<Report> {
    let cancel = shared.begin();
    blocking(move || {
        let Manual {
            email,
            name,
            secret,
            imap,
            smtp,
            starttls,
        } = account;
        let account = Account::new(&email, secret.clone(), imap.trim(), smtp.trim(), starttls)?;
        let profile = Profile {
            email: account.email().into(),
            name,
            service: None,
            imap: account.incoming(),
            smtp: account.outgoing(),
            starttls,
            remembered: false,
        };
        adopt(&app, account, profile, Some(&secret), &cancel)
    })
    .await
}

/// Reconstruye la cuenta con el secreto del sistema. No usa la red.
fn restore(dir: &std::path::Path, profile: &Profile) -> Option<Account> {
    let secret = vault::load(&profile.email).ok()??;
    match profile.service {
        Some(provider) => Account::signed_in(
            provider.into(),
            store::client(dir, provider)?,
            oauth::Grant {
                email: profile.email.clone(),
                access: String::new(),
                refresh: secret,
                expires: SystemTime::UNIX_EPOCH,
            },
        )
        .ok(),
        None => Account::new(
            &profile.email,
            secret,
            &profile.imap,
            &profile.smtp,
            profile.starttls,
        )
        .ok(),
    }
}

#[tauri::command]
async fn accounts(app: AppHandle) -> Reply<Vec<Saved>> {
    blocking(move || {
        let dir = folder(&app)?;
        let shared = app.state::<Shared>();
        let mut list = Vec::new();
        for profile in store::profiles(&dir)? {
            let key = profile.email.to_lowercase();
            let known = lock(&shared.live).contains_key(&key);
            let ready = known
                || restore(&dir, &profile).is_some_and(|account| {
                    let account = Arc::new(account);
                    if profile.remembered {
                        if let Some(token) = account.refresh_token() {
                            shared.mail.note_saved(&key, &token);
                        }
                    }
                    lock(&shared.live).entry(key).or_insert(account);
                    true
                });
            list.push(Saved {
                found: Found::from(&profile),
                email: profile.email,
                provider: profile.name,
                state: if ready { "ready" } else { "signed_out" },
            });
        }
        Ok(list)
    })
    .await
}

#[tauri::command]
async fn forget(app: AppHandle, email: String) -> Reply<()> {
    blocking(move || {
        let dir = folder(&app)?;
        let saved = store::profiles(&dir)?
            .iter()
            .any(|p| p.remembered && p.email.eq_ignore_ascii_case(&email));
        // Primero la clave: si el almacén está bloqueado, la cuenta sigue visible para reintentar.
        let shared = app.state::<Shared>();
        let removed = shared
            .mail
            .forget_secret(&email, || vault::forget(&email));
        if removed.is_err() && saved {
            return Err("No se pudo borrar la clave guardada. Desbloquea el almacén de claves del sistema y vuelve a intentarlo.".into());
        }
        store::remove(&dir, &email)?;
        let key = email.to_lowercase();
        lock(&shared.live).remove(&key);
        shared.mail.forget_account(&key);
        Ok(())
    })
    .await
}

/// La vista no elige la dirección: solo se abren páginas de ayuda conocidas.
#[tauri::command]
async fn open_help(app: AppHandle, email: String) -> Reply<()> {
    blocking(move || {
        let help = discover::lookup(email.trim())?
            .and_then(|found| found.help)
            .ok_or("Este proveedor no tiene una página de ayuda.")?;
        app.opener()
            .open_url(help, None::<&str>)
            .map_err(|_| "No se pudo abrir el navegador.".into())
    })
    .await
}

pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(message::plugin())
        .manage(Shared::default())
        .invoke_handler(tauri::generate_handler![
            services,
            discover,
            sign_in,
            cancel,
            connect,
            accounts,
            forget,
            open_help,
            mail::folders,
            mail::page,
            mail::read,
            mail::mark,
            mail::send,
            mail::pick_files,
            mail::keep_files,
            mail::drop_files,
            mail::save_file,
            mail::open_link,
            mail::set_unsaved,
        ])
        .on_window_event(mail::on_window_event)
        .run(tauri::generate_context!())
        .expect("no se pudo iniciar Correo");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saved_accounts_know_how_to_sign_in_again() {
        let access = |email: &str, service| {
            let found = Found::from(&Profile {
                email: email.into(),
                name: "Ejemplo".into(),
                service,
                imap: "imap.example.org:1993".into(),
                smtp: "smtp.example.org".into(),
                starttls: true,
                remembered: false,
            });
            assert_eq!(found.imap, "imap.example.org:1993");
            found.access
        };
        // Un dominio propio alojado en Google vuelve a entrar por el navegador.
        assert_eq!(
            access("a@empresa.example", Some(Provider::Google)),
            "google"
        );
        assert_eq!(access("a@gmail.com", None), "app_password");
        assert_eq!(access("a@icloud.com", None), "app_password");
        assert_eq!(access("a@proton.me", None), "bridge");
        assert_eq!(access("a@empresa.example", None), "password");
    }

    #[test]
    fn a_new_sign_in_cancels_the_previous_one() {
        let shared = Shared::default();
        let first = shared.begin();
        let second = shared.begin();
        assert!(first.load(Ordering::Relaxed) && !second.load(Ordering::Relaxed));
    }
}
