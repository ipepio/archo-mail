/** Lógica del alta y la gestión de cuentas: sin Vue, sin DOM y sin red. */
import type { Found, Report, Saved, Service } from './api.ts'

export const EMAIL_EMPTY = 'Escribe tu dirección de correo.'
export const EMAIL_INVALID = 'Escribe una dirección completa, como nombre@ejemplo.com.'

export const SIGN_IN_NOTE = 'Se abrirá el navegador. Correo nunca ve tu contraseña.'

export type BusyKind =
  | ''
  | 'discover'
  | 'connect'
  | 'signin'
  | 'accounts'
  | 'forget'
  | 'help'

export interface Shortcut {
  service: Service
  label: string
}

/** Lo que escribe la persona en el formulario manual antes de validar. */
export interface ManualDraft {
  email: string
  secret: string
  imap: string
  smtp: string
  starttls: boolean
}

/** Qué muestran los pasos de acceso para un correo ya consultado. */
export type AccessPlan =
  | { kind: 'service'; service: Service; title: string; note: string; button: string }
  | { kind: 'missing'; service: Service; title: string; detail: string; appPassword: boolean }
  | { kind: 'app_password'; title: string; steps: string[]; helpLabel: string | null; secretLabel: string }
  | { kind: 'bridge'; title: string; detail: string; helpLabel: string | null; secretLabel: string }
  | { kind: 'password'; title: string; detail: string; helpLabel: string | null; secretLabel: string }
  | { kind: 'unknown'; title: string; detail: string; shortcuts: Shortcut[] }

export function cleanEmail(value: string): string {
  return value.trim()
}

/** Comprobación mínima: algo antes y después de una sola @ y un dominio con punto. */
export function checkEmail(value: string): string | null {
  const email = cleanEmail(value)
  if (email === '') return EMAIL_EMPTY
  if (/\s/.test(email)) return EMAIL_INVALID
  const parts = email.split('@')
  if (parts.length !== 2) return EMAIL_INVALID
  const local = parts[0] ?? ''
  const domain = parts[1] ?? ''
  if (local === '' || domain === '') return EMAIL_INVALID
  if (!domain.includes('.') || domain.startsWith('.') || domain.endsWith('.')) return EMAIL_INVALID
  return null
}

export function serviceName(service: Service): string {
  return service === 'google' ? 'Google' : 'Microsoft'
}

export function signInButton(service: Service): string {
  return `Continuar con ${serviceName(service)}`
}

export function missingServiceTitle(service: Service): string {
  return `Falta registrar Correo en ${serviceName(service)}`
}

export function missingServiceDetail(service: Service): string {
  return (
    `Este equipo todavía no tiene dado de alta el acceso con ${serviceName(service)}. ` +
    'Consulta el README de Correo para registrarlo; hasta entonces puedes usar la configuración manual.'
  )
}

/** Servicio elegido a mano cuando el dominio no se reconoce. */
export function planService(service: Service, services: Service[], name?: string): AccessPlan {
  if (services.includes(service)) {
    return {
      kind: 'service',
      service,
      title: name ?? serviceName(service),
      note: SIGN_IN_NOTE,
      button: signInButton(service),
    }
  }
  return {
    kind: 'missing',
    service,
    title: missingServiceTitle(service),
    detail: missingServiceDetail(service),
    appPassword: service === 'google',
  }
}

export function appPasswordSteps(name: string): string[] {
  return [
    `Abre la página de ${name} y entra en tu cuenta.`,
    'Crea una contraseña de aplicación para Correo y cópiala.',
    'Pégala aquí abajo: tu contraseña de siempre no sirve.',
  ]
}

export function planAppPassword(name: string, help: string | null): AccessPlan {
  return {
    kind: 'app_password',
    title: name,
    steps: appPasswordSteps(name),
    helpLabel: help === null ? null : `Abrir la página de ${name}`,
    secretLabel: 'Contraseña de aplicación',
  }
}

export function planAccess(found: Found | null, services: Service[]): AccessPlan {
  if (found === null) {
    return {
      kind: 'unknown',
      title: 'No reconocemos este dominio',
      detail: 'Si tu correo es de Google o de Microsoft, elige un atajo. Si no, escribe los servidores a mano.',
      shortcuts: [
        { service: 'google', label: 'Es de Google' },
        { service: 'microsoft', label: 'Es de Microsoft' },
      ],
    }
  }
  const { access } = found
  if (access === 'google' || access === 'microsoft') return planService(access, services, found.name)
  if (access === 'app_password') return planAppPassword(found.name, found.help)
  if (access === 'bridge') {
    return {
      kind: 'bridge',
      title: found.name,
      detail:
        'Proton Mail necesita Proton Mail Bridge instalado y abierto en este equipo. ' +
        'Copia la contraseña que muestra Bridge y pégala aquí abajo.',
      helpLabel: found.help === null ? null : 'Abrir la página de Proton Mail Bridge',
      secretLabel: 'Contraseña de Bridge',
    }
  }
  return {
    kind: 'password',
    title: found.name,
    detail: 'Escribe la contraseña de tu cuenta. La comprobaremos antes de guardar la sesión.',
    helpLabel: null,
    secretLabel: 'Contraseña',
  }
}

export function manualHeading(): string {
  return 'Configuración manual'
}

/** Nombre del proveedor que se guarda con una cuenta añadida a mano. */
export function providerName(email: string, found: Found | null): string {
  if (found !== null && found.name.trim() !== '') return found.name
  const domain = email.split('@')[1] ?? ''
  return domain.trim() === '' ? 'Correo' : domain.trim()
}

export function statusText(busy: BusyKind): string {
  switch (busy) {
    case 'discover':
      return 'Buscando el servidor de tu correo…'
    case 'connect':
      return 'Conectando con tu cuenta…'
    case 'signin':
      return 'Termina de iniciar sesión en el navegador'
    case 'accounts':
      return 'Cargando cuentas…'
    case 'forget':
      return 'Quitando la cuenta…'
    case 'help':
      return 'Abriendo la página…'
    default:
      return ''
  }
}

export interface CheckItem {
  key: 'receive' | 'send' | 'remembered'
  label: string
  ok: boolean
  status: string
  detail: string
}

export function inboxMessages(count: number): string {
  if (count <= 0) return 'Recibidos está vacío'
  if (count === 1) return '1 mensaje en Recibidos'
  return `${count.toLocaleString('es', { useGrouping: true })} mensajes en Recibidos`
}

export function resultChecks(report: Report): CheckItem[] {
  const sendOk = report.send === null
  const rememberedOk = report.remembered === null
  return [
    {
      key: 'receive',
      label: 'Recibir',
      ok: true,
      status: 'Correcto',
      detail: inboxMessages(report.messages),
    },
    {
      key: 'send',
      label: 'Enviar',
      ok: sendOk,
      status: sendOk ? 'Correcto' : 'Aviso',
      detail: sendOk ? 'Puedes enviar correo desde esta cuenta' : (report.send ?? ''),
    },
    {
      key: 'remembered',
      label: 'Sesión guardada',
      ok: rememberedOk,
      status: rememberedOk ? 'Correcto' : 'Aviso',
      detail: rememberedOk
        ? 'No tendrás que entrar otra vez en este equipo'
        : (report.remembered ?? ''),
    },
  ]
}

export interface AccountState {
  label: string
  ok: boolean
}

export function accountState(account: Saved): AccountState {
  if (account.state === 'ready') return { label: 'Conectada', ok: true }
  return { label: 'Hay que volver a entrar', ok: false }
}

/** Los rechazos llegan como texto en español, o como Error en el demo. */
export function errorText(error: unknown): string {
  if (typeof error === 'string' && error.trim() !== '') return error.trim()
  if (error instanceof Error && error.message.trim() !== '') return error.message.trim()
  return 'No se pudo completar. Inténtalo otra vez.'
}

export function isCancelledError(error: unknown): boolean {
  const text = errorText(error).toLowerCase()
  return text === 'se ha cancelado el inicio de sesión.' || text === 'inicio de sesión cancelado'
}
