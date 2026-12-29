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
  /** Mensajes que hay en Recibidos. */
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

/** Mensaje de una carpeta. `id` es opaco: solo sirve para devolverlo a Rust. */
export interface Letter {
  id: string
  name: string
  address: string
  /** Primer destinatario; vacío si el mensaje no lo dice. */
  toName: string
  toAddress: string
  replyTo: string
  subject: string
  /** Segundos desde 1970. */
  date: number
  preview: string
  unread: boolean
  starred: boolean
}

export type FolderKind =
  | 'inbox' | 'all' | 'archive' | 'starred' | 'important'
  | 'sent' | 'drafts' | 'spam' | 'trash' | 'other'

/** Carpeta del servidor. `path` identifica; `name` se muestra. */
export interface ServerFolder {
  path: string
  name: string
  kind: FolderKind
}

export interface Folders {
  list: ServerFolder[]
  /** Sin leer en Recibidos según el servidor; null si no lo cuenta. */
  unread: number | null
}

/** Qué parte de una carpeta se pide. Las posiciones son opacas. */
export interface Query {
  mailbox: string
  unread?: boolean
  starred?: boolean
  text?: string
  /** Continúa con los mensajes anteriores a esta posición. */
  after?: string
  /** Vuelve a pedir los más nuevos y el estado de los ya cargados hasta aquí. */
  again?: string
}

export interface Page {
  /** Hasta 50 mensajes. */
  letters: Letter[]
  /** Con `again`: los ya cargados, por debajo de `letters`, que siguen en el servidor. */
  kept: { id: string; unread: boolean; starred: boolean }[]
  /** Mensajes de la carpeta o la búsqueda completa. */
  total: number
  position: string | null
  more: boolean
}

/** Los datos del archivo se quedan en Rust; la vista solo maneja su ficha. */
export interface FileInfo {
  token: string
  name: string
  size: number
}

/** Versión HTML de un mensaje. No pasa por la vista: Rust la sirve limpia en esa dirección. */
export interface Frame {
  url: string
  /** Tiene imágenes en otros servidores; no se piden salvo que se indique. */
  remote: boolean
  /** Fichas de los archivos que ya se ven dentro del mensaje. */
  embedded: string[]
}

export interface Body {
  /** Siempre está: es lo que se cita al responder. */
  text: string
  files: FileInfo[]
  html?: Frame | null
}

/** Lo que Rust cuenta sin que se le pida, con el evento `correo` de la ventana. */
export type Told =
  | { kind: 'write'; to: string; subject: string; text: string }
  | { kind: 'failed'; message: string }

export interface Outgoing {
  to: string
  subject: string
  text: string
  files: string[]
  /** `id` del mensaje que se contesta, para mantener el hilo. */
  inReplyTo: string | null
}

export type Mark = { unread: boolean } | { starred: boolean }

/** Rechazo de las operaciones de correo. `signIn`: solo se arregla volviendo a entrar. */
export interface Trouble {
  message: string
  signIn: boolean
}

export interface MailApi {
  folders(email: string): Promise<Folders>
  page(email: string, query: Query): Promise<Page>
  read(email: string, id: string): Promise<Body>
  mark(email: string, id: string, change: Mark): Promise<void>
  send(email: string, message: Outgoing): Promise<void>
  /** Diálogo del sistema. `held`: adjuntos que ya tiene el borrador, para el límite total. Vacío si se cancela. */
  pickFiles(held: string[]): Promise<FileInfo[]>
  /** Copia adjuntos recibidos a un borrador que se reenvía. */
  keepFiles(tokens: string[]): Promise<FileInfo[]>
  dropFiles(tokens: string[]): Promise<void>
  /** Diálogo del sistema para guardar. `false` si se cancela. */
  saveFile(token: string): Promise<boolean>
  openLink(url: string): Promise<void>
  /** Con borradores sin enviar, cerrar la ventana pide confirmación. */
  setUnsaved(unsaved: boolean): Promise<void>
}

export interface Api extends MailApi {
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
  folders: (email) => invoke('folders', { email }),
  page: (email, query) => invoke('page', { email, query }),
  read: (email, id) => invoke('read', { email, id }),
  mark: (email, id, change) => invoke('mark', { email, id, change }),
  send: (email, message) => invoke('send', { email, message }),
  pickFiles: (held) => invoke('pick_files', { held }),
  keepFiles: (tokens) => invoke('keep_files', { tokens }),
  dropFiles: (tokens) => invoke('drop_files', { tokens }),
  saveFile: (token) => invoke('save_file', { token }),
  openLink: (url) => invoke('open_link', { url }),
  setUnsaved: (unsaved) => invoke('set_unsaved', { unsaved }),
}
