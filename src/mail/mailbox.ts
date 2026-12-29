/** Lógica pura de la bandeja: sin Vue, sin DOM y sin red. */
import type { FolderKind, Letter, Query, ServerFolder } from '../api.ts'

/** Una vista fija, o `box:` y la ruta de otra carpeta del servidor. */
export type Folder = 'inbox' | 'unread' | 'starred' | 'drafts' | 'sent' | `box:${string}`

export interface FolderDef {
  key: Folder
  title: string
  icon: string
}

export const FOLDERS: FolderDef[] = [
  { key: 'inbox', title: 'Recibidos', icon: 'inbox' },
  { key: 'unread', title: 'Sin leer', icon: 'unread' },
  { key: 'starred', title: 'Destacados', icon: 'star' },
  { key: 'drafts', title: 'Borradores', icon: 'draft' },
  { key: 'sent', title: 'Enviados', icon: 'sent' },
]

const EXTRA: Partial<Record<FolderKind, { title: string; icon: string }>> = {
  all: { title: 'Todo el correo', icon: 'mail' },
  archive: { title: 'Archivo', icon: 'archive' },
  important: { title: 'Importantes', icon: 'important' },
  // Los borradores propios viven en la app; estos son los que guarda el proveedor.
  drafts: { title: 'Borradores del servidor', icon: 'draft' },
  spam: { title: 'Spam', icon: 'spam' },
  trash: { title: 'Papelera', icon: 'trash' },
}

/** Carpetas del servidor que no tienen ya una vista fija; primero las conocidas. */
export function extraFolders(boxes: ServerFolder[]): FolderDef[] {
  const known: FolderDef[] = []
  const seen = new Set<FolderKind>()
  for (const kind of Object.keys(EXTRA) as FolderKind[]) {
    const box = boxes.find((item) => item.kind === kind)
    const def = EXTRA[kind]
    if (box === undefined || def === undefined) continue
    seen.add(kind)
    known.push({ key: `box:${box.path}`, ...def })
  }
  const views: FolderKind[] = ['inbox', 'starred', 'sent']
  const first = new Set(
    [...seen, ...views].map((kind) => boxes.find((item) => item.kind === kind)?.path),
  )
  const others = boxes
    .filter((box) => !first.has(box.path))
    .map((box): FolderDef => ({ key: `box:${box.path}`, title: box.name, icon: 'folder' }))
    .sort((a, b) => a.title.localeCompare(b.title, 'es'))
  return [...known, ...others]
}

export function folderTitle(folder: Folder, boxes: ServerFolder[] = []): string {
  const all = [...FOLDERS, ...extraFolders(boxes)]
  return all.find((item) => item.key === folder)?.title ?? 'Recibidos'
}

/** De dónde sale cada vista. `null`: no hay nada que pedir al servidor. */
export function sourceOf(folder: Folder, boxes: ServerFolder[]): Query | null {
  const path = (kind: FolderKind) => boxes.find((box) => box.kind === kind)?.path
  if (folder.startsWith('box:')) return { mailbox: folder.slice(4) }
  switch (folder) {
    case 'inbox':
      return { mailbox: 'INBOX' }
    case 'unread':
      return { mailbox: 'INBOX', unread: true }
    case 'starred':
      return { mailbox: path('all') ?? 'INBOX', starred: true }
    case 'sent': {
      const mailbox = path('sent')
      return mailbox === undefined ? null : { mailbox }
    }
    default:
      return null
  }
}

/** Sin leer y Destacados dejan de mostrar lo que ya no cumple; el resto no filtra. */
export function inFolder(letter: Letter, folder: Folder): boolean {
  if (folder === 'unread') return letter.unread
  if (folder === 'starred') return letter.starred
  return true
}

export interface Correspondent {
  name: string
  address: string
  /** Mensaje propio: la persona que importa es quien lo recibe. */
  outgoing: boolean
}

export function correspondent(letter: Letter, own: string): Correspondent {
  const mine = letter.address.toLowerCase() === own.toLowerCase()
  if (mine && letter.toAddress !== '' && letter.toAddress.toLowerCase() !== own.toLowerCase()) {
    return { name: letter.toName, address: letter.toAddress, outgoing: true }
  }
  return { name: letter.name, address: letter.address, outgoing: false }
}

/** Nombre que se enseña. Hay mensajes, sobre todo spam, que no dicen quién los envía. */
export function shownName({ name, address, outgoing }: Correspondent): string {
  const shown = name.trim() || address.trim()
  if (shown === '') return outgoing ? '(Sin destinatario)' : '(Sin remitente)'
  return outgoing ? `Para ${shown}` : shown
}

/**
 * Enviados en esta sesión que el servidor todavía no muestra. No todos los
 * proveedores guardan una copia, así que solo se oculta la que ya aparece.
 */
export function unmatchedSent(local: Letter[], server: Letter[]): Letter[] {
  return local.filter(
    (letter) =>
      !server.some(
        (other) =>
          other.subject === letter.subject &&
          other.toAddress.toLowerCase() === letter.toAddress.toLowerCase() &&
          Math.abs(other.date - letter.date) < 600,
      ),
  )
}

export function newestFirst(letters: Letter[]): Letter[] {
  return [...letters].sort((a, b) => b.date - a.date)
}

export function normalize(value: string): string {
  return value.normalize('NFD').replace(/[\u0300-\u036f]/g, '').toLowerCase()
}

export function searchLetters(letters: Letter[], query: string): Letter[] {
  const needle = normalize(query.trim())
  if (needle === '') return letters
  return letters.filter((letter) =>
    [
      letter.subject, letter.name, letter.address, letter.toName, letter.toAddress, letter.preview,
    ].some((field) => normalize(field).includes(needle)),
  )
}

const MONTHS = ['ene', 'feb', 'mar', 'abr', 'may', 'jun', 'jul', 'ago', 'sep', 'oct', 'nov', 'dic']

function pad(value: number): string {
  return String(value).padStart(2, '0')
}

function startOfDay(date: Date): number {
  return new Date(date.getFullYear(), date.getMonth(), date.getDate()).getTime()
}

/** Hora si es hoy, «ayer», día y mes si es de este año, o día, mes y año. */
export function formatDate(seconds: number, now: Date = new Date()): string {
  const date = new Date(seconds * 1000)
  if (Number.isNaN(date.getTime())) return ''
  const days = Math.round((startOfDay(now) - startOfDay(date)) / 86_400_000)
  if (days === 0) return `${pad(date.getHours())}:${pad(date.getMinutes())}`
  if (days === 1) return 'ayer'
  const month = MONTHS[date.getMonth()] ?? ''
  if (date.getFullYear() === now.getFullYear()) return `${date.getDate()} ${month}`
  return `${date.getDate()} ${month} ${date.getFullYear()}`
}

export function isoDate(seconds: number): string {
  const date = new Date(seconds * 1000)
  if (Number.isNaN(date.getTime())) return ''
  return date.toISOString()
}

/** Fecha y hora sin robar sitio al remitente: «28 dic 2026, 22:22». */
export function formatShortDate(seconds: number): string {
  const date = new Date(seconds * 1000)
  if (Number.isNaN(date.getTime())) return ''
  const month = MONTHS[date.getMonth()] ?? ''
  const time = `${pad(date.getHours())}:${pad(date.getMinutes())}`
  return `${date.getDate()} ${month} ${date.getFullYear()}, ${time}`
}

export function formatFullDate(seconds: number): string {
  const date = new Date(seconds * 1000)
  if (Number.isNaN(date.getTime())) return ''
  return date.toLocaleString('es', { dateStyle: 'long', timeStyle: 'short' })
}

/** Iniciales del remitente; si no hay nombre, las del buzón. */
export function initials(name: string, address = ''): string {
  const words = name.trim().split(/\s+/).filter(Boolean)
  if (words.length > 0) {
    const first = Array.from(words[0] ?? '')[0] ?? ''
    if (words.length > 1) {
      const last = Array.from(words[words.length - 1] ?? '')[0] ?? ''
      return (first + last).toUpperCase()
    }
    return first.toUpperCase()
  }
  const local = address.split('@')[0] ?? address
  const first = Array.from(local.trim())[0] ?? ''
  return (first || '?').toUpperCase()
}

export function avatarTone(seed: string): 0 | 1 | 2 | 3 {
  let hash = 0
  for (const char of seed) {
    const code = char.codePointAt(0) ?? 0
    hash = (hash * 31 + code) >>> 0
  }
  return (hash % 4) as 0 | 1 | 2 | 3
}

export type TextSegment =
  | { kind: 'text'; text: string }
  | { kind: 'link'; text: string; url: string }

const LINK = /https?:\/\/[^\s<>"']+/gi
const TRAILING = /[.,;:!?…"'»\u2019\u201d)\]}]$/u

function balanced(text: string): boolean {
  return text.split('(').length === text.split(')').length
}

/** Divide el texto en tramos y enlaces http/https sin la puntuación final. */
export function linkify(text: string): TextSegment[] {
  const segments: TextSegment[] = []
  let last = 0
  LINK.lastIndex = 0
  let match: RegExpExecArray | null
  while ((match = LINK.exec(text)) !== null) {
    let candidate = match[0]
    // Un paréntesis final es del enlace si se abrió dentro: …/wiki/Sierra_(Madrid)
    while (TRAILING.test(candidate) && !(candidate.endsWith(')') && balanced(candidate))) {
      candidate = candidate.slice(0, -1)
    }
    const end = match.index + candidate.length
    if (match.index > last) {
      segments.push({ kind: 'text', text: text.slice(last, match.index) })
    }
    segments.push({ kind: 'link', text: candidate, url: candidate })
    last = end
  }
  if (last < text.length) {
    segments.push({ kind: 'text', text: text.slice(last) })
  }
  return segments
}

/** 12345 → «12.345». */
export function formatCount(count: number): string {
  return count.toLocaleString('es', { useGrouping: true })
}

const UNITS = ['B', 'kB', 'MB', 'GB']

export function formatSize(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) return '0 B'
  let value = bytes
  let unit = 0
  while (value >= 1024 && unit < UNITS.length - 1) {
    value /= 1024
    unit += 1
  }
  const name = UNITS[unit] ?? 'B'
  if (unit === 0) return `${Math.round(value)} ${name}`
  const rounded = value >= 10 ? Math.round(value) : Math.round(value * 10) / 10
  return `${String(rounded).replace('.', ',')} ${name}`
}

export interface Problem {
  message: string
  signIn: boolean
}

/** Los rechazos pueden ser texto, Error o un Trouble con signIn. */
export function problemOf(error: unknown): Problem {
  if (typeof error === 'object' && error !== null) {
    const record = error as { message?: unknown; signIn?: unknown }
    if (typeof record.message === 'string' && record.message.trim() !== '') {
      return { message: record.message.trim(), signIn: record.signIn === true }
    }
    if (error instanceof Error && error.message.trim() !== '') {
      return { message: error.message.trim(), signIn: false }
    }
  }
  if (typeof error === 'string' && error.trim() !== '') {
    return { message: error.trim(), signIn: false }
  }
  return { message: 'No se pudo completar. Inténtalo otra vez.', signIn: false }
}
