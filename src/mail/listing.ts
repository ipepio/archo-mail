/** Lista paginada de una carpeta o búsqueda. Lógica pura: sin Vue, sin DOM y sin red. */
import type { Letter, Page, Query } from '../api.ts'
import type { Folder } from './mailbox.ts'

export interface Listing {
  folder: Folder
  /** Texto buscado en el servidor; vacío si es la carpeta entera. */
  text: string
  ids: string[]
  loaded: boolean
  busy: '' | 'load' | 'refresh' | 'more'
  error: string
  /** Fallo al pedir más: no tapa lo que ya se ve. */
  moreError: string
  position: string | null
  more: boolean
  total: number
  /** Cuándo se pidió por última vez, en milisegundos. Con 0 se refresca al volver. */
  at: number
}

export type Letters = Record<string, Letter>

const FRESH = 60_000

export function listKey(folder: Folder, text: string): string {
  return `${folder}\n${text}`
}

export function newListing(folder: Folder, text: string): Listing {
  return {
    folder, text, ids: [], loaded: false, busy: '', error: '', moreError: '',
    position: null, more: false, total: 0, at: 0,
  }
}

export function isStale(listing: Listing, now: number): boolean {
  return now - listing.at > FRESH
}

/** Refrescar una lista con más de una página conserva las que ya se habían cargado. */
export function nextQuery(source: Query, listing: Listing, kind: 'load' | 'refresh' | 'more'): Query {
  const query: Query = { ...source }
  if (listing.text !== '') query.text = listing.text
  if (listing.position !== null && kind === 'more') query.after = listing.position
  if (listing.position !== null && kind === 'refresh') query.again = listing.position
  return query
}

/**
 * Incorpora una página. `pending` son los mensajes con una marca sin confirmar: vale la
 * de aquí. `openId` no desaparece de una vista filtrada mientras se lee.
 *
 * Devuelve `false`, sin tocar nada, si el servidor menciona mensajes que aquí no se
 * conocen: hay que volver a empezar la lista para no dejar huecos.
 */
export function applyPage(
  listing: Listing,
  letters: Letters,
  page: Page,
  kind: 'load' | 'refresh' | 'more',
  pending: (id: string) => boolean,
  openId: string | null,
): boolean {
  if (page.kept.some((item) => letters[item.id] === undefined)) return false
  for (const letter of page.letters) {
    const known = letters[letter.id]
    letters[letter.id] =
      known !== undefined && pending(letter.id)
        ? { ...letter, unread: known.unread, starred: known.starred }
        : letter
  }
  for (const item of page.kept) {
    const letter = letters[item.id]
    if (letter === undefined || pending(item.id)) continue
    letter.unread = item.unread
    letter.starred = item.starred
  }
  const fresh = page.letters.map((letter) => letter.id)
  const ids = new Set(
    kind === 'more' ? [...listing.ids, ...fresh] : [...fresh, ...page.kept.map((item) => item.id)],
  )
  const filtered = listing.folder === 'unread' || listing.folder === 'starred'
  if (filtered && openId !== null && listing.ids.includes(openId)) ids.add(openId)
  listing.ids = [...ids]
  listing.position = page.position
  listing.more = page.more
  listing.total = page.total
  listing.loaded = true
  return true
}

/** Olvida los mensajes que ya no están en ninguna lista ni abiertos. */
export function prune(letters: Letters, listings: Listing[], openId: string | null): void {
  const used = new Set(listings.flatMap((listing) => listing.ids))
  for (const id of Object.keys(letters)) {
    if (id !== openId && !used.has(id)) delete letters[id]
  }
}
