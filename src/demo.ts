/**
 * Implementación de `Api` para ver la interfaz en un navegador normal.
 * Datos ficticios, sin red y con latencia simulada.
 *
 * Direcciones de prueba:
 * - ana@gmail.com          → Google (inicio en el navegador)
 * - ana@outlook.com        → Microsoft, el envío falla y sale como aviso
 * - ana@icloud.com         → contraseña de aplicación
 * - ana@proton.me          → Proton Mail Bridge
 * - ana@example.org        → contraseña normal
 * - ana@empresa.example    → dominio desconocido (atajos y manual)
 * - falla@example.org      → la búsqueda del servidor falla
 * - fallo@example.org      → se encuentra, pero conectar falla
 * - sinmemoria@example.org → la sesión no se puede guardar (aviso)
 * - error@empresa.example  → el inicio en el navegador falla
 *
 * Parámetros: `?sinregistro` simula que no hay servicio registrado,
 * `?cuentas` arranca con dos cuentas guardadas y `?demo` usa estos datos
 * aunque el navegador esté dentro de una aplicación Tauri.
 */
import { demoMail } from './demo-mail.ts'
import { tauri, type Api, type Found, type Manual, type Report, type Saved, type Service } from './api.ts'

const wait = (ms: number): Promise<void> => new Promise((resolve) => setTimeout(resolve, ms))

function hasParam(name: string): boolean {
  return new URLSearchParams(window.location.search).has(name)
}

function serviceName(service: Service): string {
  return service === 'google' ? 'Google' : 'Microsoft'
}

function domainOf(email: string): string {
  return (email.split('@')[1] ?? '').trim().toLowerCase()
}

function foundFor(email: string): Found | null {
  switch (domainOf(email)) {
    case 'gmail.com':
      return {
        name: 'Gmail',
        access: 'google',
        imap: 'imap.gmail.com',
        smtp: 'smtp.gmail.com',
        starttls: true,
        help: 'https://support.google.com/mail/answer/185833',
      }
    case 'outlook.com':
    case 'hotmail.com':
      return {
        name: 'Outlook',
        access: 'microsoft',
        imap: 'outlook.office365.com',
        smtp: 'smtp.office365.com',
        starttls: true,
        help: 'https://support.microsoft.com/office/d088b986-291d-42b8-9564-9c414e2aa040',
      }
    case 'icloud.com':
      return {
        name: 'iCloud',
        access: 'app_password',
        imap: 'imap.mail.me.com',
        smtp: 'smtp.mail.me.com',
        starttls: true,
        help: 'https://support.apple.com/en-us/102525',
      }
    case 'proton.me':
      return {
        name: 'Proton Mail',
        access: 'bridge',
        imap: '127.0.0.1',
        smtp: '127.0.0.1',
        starttls: false,
        help: 'https://proton.me/support/bridge',
      }
    case 'example.org':
      return {
        name: 'Correo de ejemplo',
        access: 'password',
        imap: 'imap.example.org',
        smtp: 'smtp.example.org',
        starttls: true,
        help: null,
      }
    default:
      return null
  }
}

function reportFor(email: string, service?: Service): Report {
  const local = email.toLowerCase().split('@')[0] ?? ''
  const base: Report = { email, messages: 9, send: null, remembered: null }
  if (local === 'sinmemoria') {
    return {
      ...base,
      messages: 2,
      remembered: 'No se pudo guardar la sesión: el llavero del sistema no está disponible. Funcionará hasta cerrar Correo.',
    }
  }
  if (service === 'microsoft') {
    return {
      ...base,
      messages: 4,
      send:
        'No se pudo comprobar el envío: el servidor rechazó el permiso para enviar. ' +
        'Podrás leer el correo, pero no enviar hasta activar IMAP en outlook.com.',
    }
  }
  switch (domainOf(email)) {
    case 'gmail.com':
      return { ...base, messages: 12 }
    case 'icloud.com':
      return { ...base, messages: 3 }
    case 'proton.me':
      return { ...base, messages: 7 }
    default:
      return base
  }
}

let accountsList: Saved[] | null = null

function saved(email: string, provider: string, state: Saved['state']): Saved {
  const found = foundFor(email) ?? {
    name: provider,
    access: 'password',
    imap: `imap.${domainOf(email)}`,
    smtp: `smtp.${domainOf(email)}`,
    starttls: true,
    help: null,
  }
  return { email, provider, state, found }
}

function accountList(): Saved[] {
  if (accountsList === null) {
    accountsList = hasParam('cuentas')
      ? [
          saved('ana@example.org', 'Correo de ejemplo', 'ready'),
          saved('luis@example.org', 'Correo de ejemplo', 'signed_out'),
        ]
      : []
  }
  return accountsList
}

function remember(email: string, provider: string, state: Saved['state']): void {
  const list = accountList()
  const key = email.toLowerCase()
  const existing = list.find((account) => account.email.toLowerCase() === key)
  if (existing) {
    existing.provider = provider
    existing.state = state
  } else {
    list.push(saved(email, provider, state))
  }
}

interface PendingSignIn {
  cancel: () => void
}

let pendingSignIn: PendingSignIn | null = null

const demo: Api = {
  ...demoMail,
  async services(): Promise<Service[]> {
    return hasParam('sinregistro') ? [] : ['google', 'microsoft']
  },

  async discover(email: string): Promise<Found | null> {
    await wait(600)
    const clean = email.trim().toLowerCase()
    if (clean === 'falla@example.org') {
      throw 'No se pudo consultar el servidor de tu correo. Revisa tu conexión e inténtalo otra vez.'
    }
    return foundFor(clean)
  },

  async signIn(service: Service, email: string): Promise<Report> {
    const clean = email.trim().toLowerCase()
    await new Promise<void>((resolve, reject) => {
      const timer = setTimeout(() => {
        pendingSignIn = null
        resolve()
      }, 1500)
      pendingSignIn = {
        cancel: () => {
          clearTimeout(timer)
          pendingSignIn = null
          reject('Se ha cancelado el inicio de sesión.')
        },
      }
    })
    if (clean.startsWith('error@')) {
      throw 'No se pudo abrir el navegador. Inténtalo otra vez.'
    }
    const report = reportFor(clean, service)
    remember(clean, foundFor(clean)?.name ?? serviceName(service), 'ready')
    return report
  },

  async cancel(): Promise<void> {
    const pending = pendingSignIn
    pendingSignIn = null
    pending?.cancel()
  },

  async connect(account: Manual): Promise<Report> {
    await wait(800)
    const clean = account.email.trim().toLowerCase()
    if (clean.startsWith('fallo@')) {
      throw 'No se pudo conectar con el servidor. Comprueba los datos e inténtalo otra vez.'
    }
    const provider = account.name.trim() || domainOf(clean) || 'Correo'
    remember(clean, provider, 'ready')
    return reportFor(clean)
  },

  async accounts(): Promise<Saved[]> {
    await wait(200)
    return accountList().map((account) => ({ ...account }))
  },

  async forget(email: string): Promise<void> {
    await wait(320)
    if (email.toLowerCase().startsWith('fallo@')) {
      throw 'No se pudo borrar la clave guardada. Desbloquea el almacén de claves y vuelve a intentarlo.'
    }
    const list = accountList()
    const index = list.findIndex((account) => account.email.toLowerCase() === email.toLowerCase())
    if (index >= 0) list.splice(index, 1)
  },

  async openHelp(email: string): Promise<void> {
    const help = foundFor(email.trim().toLowerCase())?.help ?? null
    if (help === null) throw 'Este proveedor no tiene una página de ayuda.'
    window.open(help, '_blank', 'noopener,noreferrer')
  },
}

/** Dentro de Tauri usa el puente real; en un navegador normal o con `?demo`, el demo. */
export async function selectApi(): Promise<Api> {
  if ('__TAURI_INTERNALS__' in window && !hasParam('demo')) return tauri
  return demo
}

export { demo }
