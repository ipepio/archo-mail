/** Contrato con el núcleo Rust (src-tauri/src/lib.rs). Los errores llegan como texto en español. */
import { invoke } from '@tauri-apps/api/core'

export type Service = 'google' | 'microsoft'
export type Access = Service | 'app_password' | 'bridge' | 'password'

export interface Found {
  name: string
  access: Access
  imap: string
  smtp: string
  starttls: boolean
  help: string | null
}

/** Resultado de probar una cuenta. `send` puede fallar aunque se pueda leer. */
export interface Report {
  email: string
  messages: number
  send: string | null
  /** Motivo por el que la sesión no se pudo guardar; null si quedó guardada. */
  remembered: string | null
}

export interface Saved {
  email: string
  provider: string
  state: 'ready' | 'signed_out'
  /** Cómo volver a entrar sin preguntar otra vez los servidores. */
  found: Found
}

export interface Manual {
  email: string
  name: string
  secret: string
  imap: string
  smtp: string
  starttls: boolean
}

export interface Api {
  /** Servicios con registro OAuth disponible en esta instalación. */
  services(): Promise<Service[]>
  discover(email: string): Promise<Found | null>
  /** Abre el navegador y espera a que la persona termine o cancele. */
  signIn(service: Service, email: string): Promise<Report>
  /** Abandona el acceso o la conexión en curso: la cuenta no se añade. */
  cancel(): Promise<void>
  connect(account: Manual): Promise<Report>
  accounts(): Promise<Saved[]>
  forget(email: string): Promise<void>
  openHelp(email: string): Promise<void>
}

export const tauri: Api = {
  services: () => invoke('services'),
  discover: (email) => invoke('discover', { email }),
  signIn: (service, email) => invoke('sign_in', { service, email }),
  cancel: () => invoke('cancel'),
  connect: (account) => invoke('connect', { account }),
  accounts: () => invoke('accounts'),
  forget: (email) => invoke('forget', { email }),
  openHelp: (email) => invoke('open_help', { email }),
}
