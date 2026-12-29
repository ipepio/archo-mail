<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, reactive, ref, watch } from 'vue'
import type { Api, Body, Letter, Mark, Outgoing, Page, Saved, ServerFolder, Told } from '../api.ts'
import { forwardDraft, isEmpty, newDraft, replyDraft, type Draft } from '../draft.ts'
import {
  applyPage,
  isStale,
  listKey,
  newListing,
  nextQuery,
  prune,
  type Letters,
  type Listing,
} from './listing.ts'
import {
  extraFolders,
  folderTitle,
  inFolder,
  newestFirst,
  problemOf,
  searchLetters,
  sourceOf,
  unmatchedSent,
  type Folder,
} from './mailbox.ts'
import Rail from './Rail.vue'
import LetterList from './LetterList.vue'
import Reader from './Reader.vue'
import Composer from '../compose/Composer.vue'

const props = defineProps<{ api: Api; accounts: Saved[]; active: boolean }>()
const emit = defineEmits<{ manage: []; add: []; enter: [account: Saved] }>()

interface AccountState {
  email: string
  savedState: Saved['state']
  /** Cada mensaje una sola vez, aunque esté en varias listas. */
  letters: Letters
  lists: Record<string, Listing>
  /** Carpetas del servidor; null hasta que llegan. */
  boxes: ServerFolder[] | null
  boxesError: string
  /** Sin leer en Recibidos según el servidor. */
  unread: number | null
  signedOut: boolean
  folder: Folder
  query: string
  /** Texto que se ha pedido buscar al servidor: sigue a `query` con una pausa. */
  search: string
  selectedId: string | null
  openId: string | null
  showReader: boolean
  drafts: Draft[]
  draftTimes: Record<string, number>
  sent: Letter[]
  bodies: Record<string, Body>
  bodyErrors: Record<string, string>
  reading: string | null
  pendingRead: string | null
  noAutoRead: string | null
}

interface Notice {
  id: number
  kind: 'ok' | 'error'
  text: string
}

const states = reactive<Record<string, AccountState>>({})
const currentEmail = ref<string | null>(null)
const openDraft = ref<Draft | null>(null)
const notices = ref<Notice[]>([])
const listRef = ref<InstanceType<typeof LetterList> | null>(null)
const readerRef = ref<InstanceType<typeof Reader> | null>(null)

const markQueues = new Map<string, Promise<void>>()
const markStamps = new Map<string, { unread: number; starred: number }>()
const boxTasks = new Map<string, Promise<void>>()
const readVersions = new Map<string, number>()
const noticeTimers = new Map<number, ReturnType<typeof setTimeout>>()

let nextNotice = 0
let sentCounter = 0
let forwarding = false
let searchTimer: ReturnType<typeof setTimeout> | undefined

const SEARCH_PAUSE = 450
const MIN_SEARCH = 2

function createState(account: Saved): AccountState {
  return {
    email: account.email,
    savedState: account.state,
    letters: {},
    lists: {},
    boxes: null,
    boxesError: '',
    unread: null,
    signedOut: account.state === 'signed_out',
    folder: 'inbox',
    query: '',
    search: '',
    selectedId: null,
    openId: null,
    showReader: false,
    drafts: [],
    draftTimes: {},
    sent: [],
    bodies: {},
    bodyErrors: {},
    reading: null,
    pendingRead: null,
    noAutoRead: null,
  }
}

function ensureState(account: Saved): AccountState {
  const existing = states[account.email]
  if (existing !== undefined) return existing
  const created: AccountState = reactive(createState(account))
  states[account.email] = created
  return created
}

const currentAccount = computed<Saved | null>(() => {
  if (currentEmail.value === null) return null
  return props.accounts.find((account) => account.email === currentEmail.value) ?? null
})

const currentState = computed<AccountState | null>(() => {
  if (currentEmail.value === null) return null
  return states[currentEmail.value] ?? null
})

const boxes = computed(() => currentState.value?.boxes ?? [])
const extras = computed(() => extraFolders(boxes.value))

/** Borradores vive aquí, y Enviados también si el servidor no tiene esa carpeta. */
const localFolder = computed(() => {
  const st = currentState.value
  if (st === null) return false
  if (st.folder === 'drafts') return true
  return st.boxes !== null && sourceOf(st.folder, st.boxes) === null
})

const typed = computed(() => currentState.value?.query.trim() ?? '')

const folderListing = computed<Listing | null>(() => {
  const st = currentState.value
  return st === null ? null : (st.lists[listKey(st.folder, '')] ?? null)
})

/** Resultados del servidor, solo si corresponden a lo que hay escrito. */
const searchListing = computed<Listing | null>(() => {
  const st = currentState.value
  if (st === null || typed.value === '' || st.search !== typed.value) return null
  return st.lists[listKey(st.folder, st.search)] ?? null
})

const activeListing = computed(() => (typed.value === '' ? folderListing.value : searchListing.value))

const searching = computed(() => {
  if (typed.value.length < MIN_SEARCH || localFolder.value) return false
  const listing = searchListing.value
  return listing === null || (!listing.loaded && listing.error === '')
})

const listTitle = computed(() =>
  currentState.value === null ? 'Recibidos' : folderTitle(currentState.value.folder, boxes.value),
)

function draftRow(st: AccountState, draft: Draft): Letter {
  return {
    id: draft.key,
    name: draft.to.trim() === '' ? 'Sin destinatario' : draft.to.trim(),
    address: '',
    toName: '',
    toAddress: '',
    replyTo: '',
    subject: draft.subject,
    date: st.draftTimes[draft.key] ?? 0,
    preview: draft.sending ? 'Enviando…' : (draft.problem?.message ?? excerpt(draft.text)),
    unread: false,
    starred: false,
  }
}

function excerpt(text: string): string {
  return text.replace(/\s+/g, ' ').trim().slice(0, 160)
}

const baseItems = computed<Letter[]>(() => {
  const st = currentState.value
  if (st === null) return []
  if (st.folder === 'drafts') {
    return st.drafts
      .filter((draft) => !isEmpty(draft))
      .map((draft) => draftRow(st, draft))
      .sort((a, b) => b.date - a.date)
  }
  const rows = lettersOf(st, folderListing.value)
  if (st.folder === 'sent') return newestFirst([...unmatchedSent(st.sent, rows), ...rows])
  return newestFirst(visibleIn(st, rows))
})

function lettersOf(st: AccountState, listing: Listing | null): Letter[] {
  return (listing?.ids ?? []).flatMap((id) => st.letters[id] ?? [])
}

/** El mensaje abierto sigue en su carpeta aunque al leerlo deje de cumplir el filtro. */
function visibleIn(st: AccountState, letters: Letter[]): Letter[] {
  return letters.filter((letter) => inFolder(letter, st.folder) || letter.id === st.openId)
}

/** Lo ya cargado responde al instante; el servidor añade el resto de la carpeta. */
const visibleItems = computed<Letter[]>(() => {
  const st = currentState.value
  if (st === null) return []
  if (typed.value === '') return baseItems.value
  const local = searchLetters(baseItems.value, typed.value)
  const known = new Set(local.map((letter) => letter.id))
  const remote = visibleIn(st, lettersOf(st, searchListing.value)).filter(
    (letter) => !known.has(letter.id),
  )
  return remote.length === 0 ? local : newestFirst([...local, ...remote])
})

const unreadCount = computed(() => {
  const st = currentState.value
  if (st === null) return 0
  if (st.unread !== null) return st.unread
  return lettersOf(st, st.lists[listKey('inbox', '')] ?? null).filter((letter) => letter.unread).length
})
const draftCount = computed(
  () => currentState.value?.drafts.filter((draft) => !isEmpty(draft)).length ?? 0,
)

const emptyMessage = computed(() => {
  const st = currentState.value
  if (st === null) return ''
  if (typed.value !== '') {
    return 'No hay mensajes que coincidan con la búsqueda.'
  }
  switch (st.folder) {
    case 'drafts':
      return 'No hay borradores en esta sesión. Los que escribas en esta cuenta aparecerán aquí.'
    case 'sent':
      return localFolder.value
        ? 'No hay mensajes enviados en esta sesión desde esta cuenta.'
        : 'No hay mensajes enviados desde esta cuenta.'
    case 'unread':
      return 'No tienes mensajes sin leer.'
    case 'starred':
      return 'No hay mensajes destacados.'
    case 'inbox':
      return 'No hay mensajes en Recibidos.'
    default:
      return 'Esta carpeta está vacía.'
  }
})

const openLetter = computed<Letter | null>(() => {
  const st = currentState.value
  if (st === null || st.openId === null) return null
  return st.letters[st.openId] ?? st.sent.find((letter) => letter.id === st.openId) ?? null
})

/** Copia de lo enviado en esta sesión: se puede leer, no contestar ni marcar. */
const openLocal = computed(
  () => currentState.value?.sent.some((letter) => letter.id === openLetter.value?.id) ?? false,
)

const openBody = computed<Body | null>(() => {
  const st = currentState.value
  if (st === null || st.openId === null) return null
  return st.bodies[st.openId] ?? null
})

const openError = computed(() => {
  const st = currentState.value
  if (st === null || st.openId === null) return ''
  return st.bodyErrors[st.openId] ?? ''
})

const openLoading = computed(() => openBody.value === null && openError.value === '')

const reading = computed(() => {
  const st = currentState.value
  return st !== null && st.showReader && st.openId !== null && openLetter.value !== null
})

const hasUnsaved = computed(() =>
  Object.values(states).some((st) => st.drafts.some((draft) => !isEmpty(draft))),
)

/** Las respuestas en camino dejan de valer: sus listas y lecturas ya no son estas. */
function invalidate(email: string): void {
  boxTasks.delete(email)
  readVersions.set(email, (readVersions.get(email) ?? 0) + 1)
}

function removeDraft(st: AccountState, key: string): void {
  const index = st.drafts.findIndex((draft) => draft.key === key)
  if (index >= 0) st.drafts.splice(index, 1)
  delete st.draftTimes[key]
}

function releaseFiles(drafts: Draft[]): void {
  const tokens = drafts.flatMap((draft) => draft.files.map((file) => file.token))
  if (tokens.length > 0) void props.api.dropFiles(tokens).catch(() => {})
}

function removeAccount(email: string): void {
  if (openDraft.value?.from === email) openDraft.value = null
  releaseFiles(states[email]?.drafts ?? [])
  delete states[email]
  for (const key of [...markQueues.keys()]) {
    if (key.startsWith(`${email}\n`)) markQueues.delete(key)
  }
  for (const key of [...markStamps.keys()]) {
    if (key.startsWith(`${email}\n`)) markStamps.delete(key)
  }
  boxTasks.delete(email)
  readVersions.delete(email)
  if (currentEmail.value === email) currentEmail.value = null
}

function syncAccounts(list: Saved[]): void {
  const emails = new Set(list.map((account) => account.email))
  for (const email of Object.keys(states)) {
    if (!emails.has(email)) removeAccount(email)
  }
  for (const account of list) {
    const st = ensureState(account)
    if (st.savedState === account.state) continue
    const wasSignedOut = st.savedState === 'signed_out' || st.signedOut
    st.savedState = account.state
    if (account.state === 'signed_out') {
      closeSession(st)
      invalidate(account.email)
    } else if (wasSignedOut) {
      invalidate(account.email)
      for (const key of [...markQueues.keys()]) {
        if (key.startsWith(`${account.email}\n`)) markQueues.delete(key)
      }
      for (const key of [...markStamps.keys()]) {
        if (key.startsWith(`${account.email}\n`)) markStamps.delete(key)
      }
      st.signedOut = false
      st.letters = {}
      st.lists = {}
      st.boxes = null
      st.boxesError = ''
      st.unread = null
      st.selectedId = null
      st.openId = null
      st.showReader = false
      st.bodies = {}
      st.bodyErrors = {}
      st.reading = null
      st.pendingRead = null
      st.noAutoRead = null
    }
  }
  if (currentEmail.value === null || !emails.has(currentEmail.value)) {
    currentEmail.value = list[0]?.email ?? null
  }
}

function closeSession(st: AccountState): void {
  st.signedOut = true
  st.openId = null
  st.showReader = false
  st.noAutoRead = null
  st.pendingRead = null
}

/** Solo la cuenta visible usa la red; las demás se cargan al elegirlas. */
function loadPending(): void {
  if (!props.active) return
  const account = currentAccount.value
  const st = currentState.value
  if (account === null || st === null) return
  if (account.state === 'signed_out') {
    st.signedOut = true
    return
  }
  st.signedOut = false
  void visit(st)
}

/** Asegura lo que se está viendo: lo carga, o lo refresca si hace rato que no se pide. */
async function visit(st: AccountState, force = false): Promise<void> {
  // Desde Borradores, actualizar pone al día Recibidos, que es lo que se vería al volver.
  const folder = st.folder === 'drafts' ? 'inbox' : st.folder
  const text = st.folder === 'drafts' ? '' : st.search
  // Recibidos y Sin leer no dependen de los nombres del servidor: no esperan.
  if (folder !== 'inbox' && folder !== 'unread') await loadBoxes(st)
  if (states[st.email] !== st || st.signedOut) return
  let refreshed = force
  if (sourceOf(folder, st.boxes ?? []) !== null || st.boxes === null) {
    const listing = listingFor(st, folder, text)
    if (listing.loaded) refreshed ||= isStale(listing, Date.now())
    if (!listing.loaded) await load(st, listing, 'load')
    else if (refreshed) await load(st, listing, 'refresh')
  }
  if (states[st.email] !== st || st.signedOut) return
  await loadBoxes(st, refreshed)
}

function listingFor(st: AccountState, folder: Folder, text: string): Listing {
  const key = listKey(folder, text)
  st.lists[key] ??= newListing(folder, text)
  return st.lists[key]
}

function loadBoxes(st: AccountState, force = false): Promise<void> {
  const running = boxTasks.get(st.email)
  if (running !== undefined) return running
  if (st.boxes !== null && !force) return Promise.resolve()
  const task = props.api
    .folders(st.email)
    .then(
      (found) => {
        if (states[st.email] !== st || boxTasks.get(st.email) !== task) return
        st.boxes = found.list
        st.boxesError = ''
        st.unread = found.unread
      },
      (failure) => {
        if (states[st.email] !== st || boxTasks.get(st.email) !== task) return
        const problem = problemOf(failure)
        if (problem.signIn) closeSession(st)
        // Si ya se veían, siguen valiendo: el fallo de red lo cuenta la lista.
        else if (st.boxes === null) st.boxesError = problem.message
      },
    )
    .finally(() => {
      if (boxTasks.get(st.email) === task) boxTasks.delete(st.email)
    })
  boxTasks.set(st.email, task)
  return task
}

async function load(
  st: AccountState,
  listing: Listing,
  kind: 'load' | 'refresh' | 'more',
): Promise<void> {
  if (listing.busy !== '') return
  const key = listKey(listing.folder, listing.text)
  // Quien cierra la sesión o cambia la búsqueda retira la lista: su respuesta ya no cuenta.
  const current = (): boolean => states[st.email] === st && st.lists[key] === listing
  const source = sourceOf(listing.folder, st.boxes ?? [])
  if (source === null) {
    listing.error = st.boxesError
    return
  }
  listing.busy = kind
  // Pedir más no borra el aviso de que actualizar ha fallado.
  if (kind !== 'more') listing.error = ''
  listing.moreError = ''
  const pending = (id: string): boolean => markQueues.has(`${st.email}\n${id}`)
  const take = (page: Page, how: typeof kind): boolean =>
    applyPage(listing, st.letters, page, how, pending, st.openId)
  try {
    let page = await props.api.page(st.email, nextQuery(source, listing, kind))
    if (!current()) return
    if (!take(page, kind)) {
      page = await props.api.page(st.email, nextQuery(source, listing, 'load'))
      if (!current()) return
      take(page, 'load')
    }
    if (kind !== 'more') {
      listing.at = Date.now()
      prune(st.letters, Object.values(st.lists), st.openId)
    }
  } catch (failure) {
    if (!current()) return
    const problem = problemOf(failure)
    if (problem.signIn) closeSession(st)
    else if (kind === 'more') listing.moreError = problem.message
    else listing.error = problem.message
  } finally {
    listing.busy = ''
  }
}

function loadMore(): void {
  const st = currentState.value
  const listing = activeListing.value
  if (st === null || listing === null || !listing.more || !listing.loaded) return
  void load(st, listing, 'more')
}

function refreshActive(): void {
  const account = currentAccount.value
  const st = currentState.value
  if (account === null || st === null) return
  if (account.state === 'signed_out') {
    st.signedOut = true
    return
  }
  void visit(st, true)
}

/** Al volver a la ventana, lo que se ve se pone al día sin tener que pedirlo. */
function onFocus(): void {
  if (!props.active || currentState.value?.signedOut !== false) return
  const listing = folderListing.value
  if (listing !== null && listing.loaded && isStale(listing, Date.now())) refreshActive()
}

function setSearch(st: AccountState, text: string): void {
  clearTimeout(searchTimer)
  if (st.search === text) return
  if (st.search !== '') delete st.lists[listKey(st.folder, st.search)]
  st.search = text
  prune(st.letters, Object.values(st.lists), st.openId)
}

/** Busca ya en toda la carpeta, sin esperar a la pausa. */
function searchNow(): void {
  const st = currentState.value
  if (st === null || localFolder.value || typed.value.length < MIN_SEARCH) return
  setSearch(st, typed.value)
  void visit(st)
}

function changeFolder(folder: Folder): void {
  const st = currentState.value
  if (st === null) return
  setSearch(st, '')
  st.folder = folder
  st.query = ''
  st.selectedId = null
  st.openId = null
  st.showReader = false
  st.noAutoRead = null
  st.pendingRead = null
  if (!st.signedOut) void visit(st)
}

function setQuery(value: string): void {
  const st = currentState.value
  if (st === null) return
  st.query = value
  clearTimeout(searchTimer)
  if (value.trim() === '') setSearch(st, '')
  else searchTimer = setTimeout(searchNow, SEARCH_PAUSE)
}

function selectAccount(email: string): void {
  if (!props.accounts.some((account) => account.email === email)) return
  clearTimeout(searchTimer)
  currentEmail.value = email
}

function startRead(st: AccountState, id: string): void {
  if (st.reading !== null) {
    st.pendingRead = st.reading === id ? null : id
    return
  }
  if (st.bodies[id] !== undefined) return
  st.reading = id
  st.pendingRead = null
  const version = readVersions.get(st.email) ?? 0
  void props.api.read(st.email, id).then(
    (body) => {
      if (states[st.email] !== st || (readVersions.get(st.email) ?? 0) !== version) return
      st.bodies[id] = body
      delete st.bodyErrors[id]
      if (st.openId === id) autoRead(st, id)
    },
    (failure) => {
      if (states[st.email] !== st || (readVersions.get(st.email) ?? 0) !== version) return
      const problem = problemOf(failure)
      if (problem.signIn) {
        closeSession(st)
      } else {
        st.bodyErrors[id] = problem.message
      }
    },
  ).finally(() => {
    if (states[st.email] !== st || (readVersions.get(st.email) ?? 0) !== version) return
    if (st.reading === id) st.reading = null
    const next = st.pendingRead
    st.pendingRead = null
    if (
      next !== null &&
      next !== id &&
      st.bodies[next] === undefined &&
      (st.bodyErrors[next] ?? '') === ''
    ) {
      startRead(st, next)
    }
  })
}

function retryRead(): void {
  const st = currentState.value
  if (st === null || st.openId === null) return
  const id = st.openId
  delete st.bodyErrors[id]
  startRead(st, id)
}

function autoRead(st: AccountState, id: string): void {
  if (st.noAutoRead === id) return
  if (st.letters[id]?.unread !== true) return
  changeMark(st, id, 'unread', false)
}

function openItem(st: AccountState, id: string): void {
  st.selectedId = id
  const draft = st.drafts.find((item) => item.key === id)
  if (draft !== undefined) {
    st.openId = null
    st.showReader = false
    st.noAutoRead = null
    st.pendingRead = null
    openDraftFor(draft)
    return
  }
  const letter = st.letters[id] ?? st.sent.find((item) => item.id === id)
  if (letter === undefined) return
  const sameOpen = st.openId === id && st.showReader
  // Rust guarda los últimos cuerpos y caduca sus adjuntos: aquí solo vive el que se lee.
  for (const key of Object.keys(st.bodies)) {
    if (key !== id && !st.sent.some((item) => item.id === key)) delete st.bodies[key]
  }
  st.openId = id
  st.showReader = true
  if (!sameOpen) st.noAutoRead = null
  // Con las dos columnas a la vista, el teclado sigue en la lista.
  if (narrow()) void nextTick(() => readerRef.value?.focusBody())
  if (st.bodies[id] !== undefined) {
    st.pendingRead = null
    if (!sameOpen) autoRead(st, id)
  } else if ((st.bodyErrors[id] ?? '') !== '') {
    st.pendingRead = null
  } else {
    startRead(st, id)
  }
}

function selectRow(id: string): void {
  const st = currentState.value
  if (st !== null) openItem(st, id)
}

function backToList(st: AccountState): void {
  st.showReader = false
  st.openId = null
  st.noAutoRead = null
  st.pendingRead = null
  void nextTick(() => listRef.value?.focusSelected())
}

function backCurrent(): void {
  const st = currentState.value
  if (st !== null) backToList(st)
}

function settleMark(key: string, task: Promise<void>): void {
  if (markQueues.get(key) !== task) return
  markQueues.delete(key)
  markStamps.delete(key)
}

function inInbox(st: AccountState, id: string): boolean {
  return Object.values(st.lists).some(
    (listing) =>
      sourceOf(listing.folder, st.boxes ?? [])?.mailbox === 'INBOX' && listing.ids.includes(id),
  )
}

function countUnread(st: AccountState, unread: boolean): void {
  if (st.unread !== null) st.unread = Math.max(0, st.unread + (unread ? 1 : -1))
}

function changeMark(st: AccountState, id: string, field: 'unread' | 'starred', value: boolean): void {
  const letter = st.letters[id]
  if (letter === undefined || letter[field] === value) return
  const previous = letter[field]
  letter[field] = value
  const counts = field === 'unread' && inInbox(st, id)
  if (counts) countUnread(st, value)
  // El mismo mensaje puede estar en otra carpeta con otro identificador.
  for (const listing of Object.values(st.lists)) if (listing !== activeListing.value) listing.at = 0
  const key = `${st.email}\n${id}`
  const stamps = markStamps.get(key) ?? { unread: 0, starred: 0 }
  stamps[field] += 1
  const stamp = stamps[field]
  markStamps.set(key, stamps)
  let change: Mark
  if (field === 'unread') change = { unread: value }
  else change = { starred: value }
  const previousTask = markQueues.get(key) ?? Promise.resolve()
  const task = previousTask
    .catch(() => undefined)
    .then(() => props.api.mark(st.email, id, change))
  markQueues.set(key, task)
  task.then(
    () => {
      settleMark(key, task)
    },
    (failure) => {
      const current = markStamps.get(key)
      settleMark(key, task)
      if (states[st.email] !== st) return
      if (current !== undefined && current[field] === stamp) {
        const live = st.letters[id]
        if (live !== undefined) live[field] = previous
        if (counts) countUnread(st, previous)
      }
      notifyError(problemOf(failure).message)
    },
  )
}

function starCurrent(): void {
  const st = currentState.value
  if (st === null) return
  const letter = openLetter.value ?? visibleItems.value.find((item) => item.id === st.selectedId) ?? null
  if (letter === null || openLocal.value) return
  changeMark(st, letter.id, 'starred', !letter.starred)
}

function unreadCurrent(): void {
  const st = currentState.value
  if (st === null) return
  const letter = openLetter.value ?? visibleItems.value.find((item) => item.id === st.selectedId) ?? null
  if (letter === null) return
  if (st.openId === letter.id) st.noAutoRead = letter.id
  changeMark(st, letter.id, 'unread', true)
}

function registerDraft(st: AccountState, draft: Draft): void {
  st.drafts.push(draft)
  st.draftTimes[draft.key] = Math.floor(Date.now() / 1000)
}

function parkOpenDraft(): void {
  const current = openDraft.value
  if (current === null) return
  const owner = states[current.from]
  if (owner !== undefined && isEmpty(current)) removeDraft(owner, current.key)
}

function openComposer(draft: Draft): void {
  parkOpenDraft()
  openDraft.value = draft
}

function compose(): void {
  const st = currentState.value
  if (st === null) return
  const draft: Draft = reactive(newDraft(st.email))
  registerDraft(st, draft)
  openComposer(draft)
}

function openDraftFor(draft: Draft): void {
  if (openDraft.value?.key !== draft.key) openComposer(draft)
}

function replyCurrent(): void {
  const st = currentState.value
  const letter = openLetter.value
  const body = openBody.value
  if (st === null || letter === null || body === null || openLocal.value) return
  const draft: Draft = reactive(replyDraft(st.email, letter, body))
  registerDraft(st, draft)
  openComposer(draft)
}

async function forwardCurrent(): Promise<void> {
  const st = currentState.value
  const letter = openLetter.value
  const body = openBody.value
  if (st === null || letter === null || body === null || openLocal.value || forwarding) return
  forwarding = true
  try {
    const files =
      body.files.length > 0
        ? await props.api.keepFiles(body.files.map((file) => file.token))
        : []
    if (states[st.email] !== st) return
    const draft: Draft = reactive(forwardDraft(st.email, letter, body, files))
    registerDraft(st, draft)
    openComposer(draft)
  } catch (failure) {
    notifyError(problemOf(failure).message)
  } finally {
    forwarding = false
  }
}

function closeComposer(): void {
  const draft = openDraft.value
  if (draft === null) return
  const owner = states[draft.from]
  if (owner !== undefined && isEmpty(draft)) removeDraft(owner, draft.key)
  leaveComposer()
}

function discardComposer(): void {
  const draft = openDraft.value
  if (draft === null) return
  releaseFiles([draft])
  const owner = states[draft.from]
  if (owner !== undefined) removeDraft(owner, draft.key)
  leaveComposer()
}

/** Al cerrarse el redactor, el teclado vuelve a donde se estaba leyendo. */
function leaveComposer(): void {
  openDraft.value = null
  void nextTick(() => {
    if (document.activeElement !== null && document.activeElement !== document.body) return
    if (narrowReading()) readerRef.value?.focusBody()
    else listRef.value?.focusSelected()
  })
}

/** El resultado se anota aunque el redactor ya se haya cerrado o muestre otro borrador. */
async function sendDraft(draft: Draft, message: Outgoing): Promise<void> {
  if (draft.sending) return
  draft.sending = true
  draft.problem = null
  try {
    await props.api.send(draft.from, message)
  } catch (failure) {
    draft.sending = false
    draft.problem = problemOf(failure)
    if (openDraft.value?.key !== draft.key && states[draft.from] !== undefined) {
      notifyError(`No se pudo enviar «${message.subject || 'Sin asunto'}». Sigue en Borradores.`)
    }
    return
  }
  const owner = states[draft.from]
  if (owner !== undefined) {
    removeDraft(owner, draft.key)
    const id = `sent-${++sentCounter}`
    owner.bodies[id] = { text: message.text, files: draft.files.map((file) => ({ ...file })) }
    owner.sent.unshift({
      id,
      name: '',
      address: draft.from,
      toName: '',
      toAddress: message.to,
      replyTo: '',
      subject: message.subject,
      date: Math.floor(Date.now() / 1000),
      preview: excerpt(message.text),
      unread: false,
      starred: false,
    })
    const listing = owner.lists[listKey('sent', '')]
    if (listing !== undefined) listing.at = 0
  }
  if (openDraft.value?.key === draft.key) leaveComposer()
  notifyOk('Mensaje enviado')
}

function saveAttachment(token: string): void {
  void props.api.saveFile(token).then(
    (saved) => {
      if (saved) notifyOk('Archivo guardado')
    },
    (failure) => {
      notifyError(problemOf(failure).message)
    },
  )
}

function openLink(url: string): void {
  void props.api.openLink(url).catch((failure) => {
    notifyError(problemOf(failure).message)
  })
}

/** Un enlace pulsado dentro del mensaje: escribir a alguien, o el motivo de que no se abra. */
function onTold(event: Event): void {
  const told = (event as CustomEvent<Told>).detail
  if (told.kind === 'failed') {
    notifyError(told.message)
    return
  }
  const st = currentState.value
  if (st === null || !props.active) return
  const { to, subject, text } = told
  const draft: Draft = reactive(newDraft(st.email, { to, subject, text }))
  registerDraft(st, draft)
  openComposer(draft)
}

function enterFor(email: string): void {
  const account = props.accounts.find((item) => item.email === email)
  if (account !== undefined) emit('enter', account)
}

function enterCurrent(): void {
  if (currentEmail.value !== null) enterFor(currentEmail.value)
}

function dismissNotice(id: number): void {
  const timer = noticeTimers.get(id)
  if (timer !== undefined) {
    clearTimeout(timer)
    noticeTimers.delete(id)
  }
  notices.value = notices.value.filter((notice) => notice.id !== id)
}

function addNotice(kind: Notice['kind'], text: string): void {
  const id = ++nextNotice
  for (const same of notices.value.filter((notice) => notice.text === text)) dismissNotice(same.id)
  notices.value.push({ id, kind, text })
  if (kind === 'ok') {
    const timer = setTimeout(() => dismissNotice(id), 4000)
    noticeTimers.set(id, timer)
  }
}

function notifyOk(text: string): void {
  addNotice('ok', text)
}

function notifyError(text: string): void {
  addNotice('error', text)
}

function narrow(): boolean {
  return typeof window !== 'undefined' && window.matchMedia('(max-width: 619px)').matches
}

function narrowReading(): boolean {
  const st = currentState.value
  return narrow() && st !== null && st.showReader && st.openId !== null
}

function moveSelection(delta: number): void {
  const st = currentState.value
  if (st === null) return
  const items = visibleItems.value
  if (items.length === 0) return
  const index = items.findIndex((letter) => letter.id === st.selectedId)
  let nextIndex: number
  if (index < 0) nextIndex = delta > 0 ? 0 : items.length - 1
  else nextIndex = Math.min(items.length - 1, Math.max(0, index + delta))
  const item = items[nextIndex]
  if (item === undefined) return
  st.selectedId = item.id
  if (nextIndex === items.length - 1) loadMore()
  if (!narrowReading()) void nextTick(() => listRef.value?.focusSelected())
}

function openSelected(): void {
  const st = currentState.value
  if (st === null || st.selectedId === null) return
  openItem(st, st.selectedId)
}

function isEditable(target: EventTarget | null): boolean {
  if (!(target instanceof HTMLElement)) return false
  if (target.isContentEditable) return true
  const tag = target.tagName
  return tag === 'INPUT' || tag === 'TEXTAREA' || tag === 'SELECT'
}

function isButtonLike(target: EventTarget | null): boolean {
  if (!(target instanceof Element)) return false
  return (
    target.closest('button, a[href], [role="button"], [role="menuitem"], [role="menuitemradio"]') !==
    null
  )
}

function onKey(event: KeyboardEvent): void {
  // Recargar la página perdería los borradores: F5 y Ctrl+R solo actualizan la bandeja.
  const reload = event.key === 'F5' || ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === 'r')
  if (reload) {
    event.preventDefault()
    if (props.active && !event.repeat) refreshActive()
    return
  }
  if (
    !props.active ||
    event.defaultPrevented ||
    event.ctrlKey ||
    event.altKey ||
    event.metaKey ||
    event.isComposing
  ) {
    return
  }
  const target = event.target
  // El redactor atiende sus teclas; a pantalla completa, además, bloquea el fondo.
  if (target instanceof Element && target.closest('.compose') !== null) return
  if (document.querySelector('.compose-full') !== null) return
  const editable = isEditable(target)
  const key = event.key.length === 1 ? event.key.toLowerCase() : event.key
  const st = currentState.value

  if (editable) {
    if (key !== 'Escape') return
    if (target instanceof HTMLElement && target.id === 'mail-search') {
      if (st !== null && st.query !== '') {
        event.preventDefault()
        setQuery('')
      } else {
        target.blur()
      }
      return
    }
  }

  if (key === 'Escape') {
    if (st !== null && st.query !== '') {
      event.preventDefault()
      setQuery('')
      return
    }
    if (st !== null && narrow() && st.showReader) {
      event.preventDefault()
      backToList(st)
      return
    }
    return
  }

  if (editable || st === null) return
  // Dentro del mensaje, las flechas desplazan el texto.
  const inReader = target instanceof Element && target.closest('.mail-reader') !== null
  if (inReader && (key === 'ArrowDown' || key === 'ArrowUp')) return

  switch (key) {
    case 'ArrowDown':
    case 'j':
      event.preventDefault()
      moveSelection(1)
      return
    case 'ArrowUp':
    case 'k':
      event.preventDefault()
      moveSelection(-1)
      return
    case 'Enter':
      if (isButtonLike(target)) return
      if (st.selectedId !== null) {
        event.preventDefault()
        openSelected()
      }
      return
    case 'r':
      event.preventDefault()
      replyCurrent()
      return
    case 'f':
      event.preventDefault()
      void forwardCurrent()
      return
    case 's':
      event.preventDefault()
      starCurrent()
      return
    case 'u':
      event.preventDefault()
      unreadCurrent()
      return
    case 'c':
      event.preventDefault()
      compose()
      return
    case '/':
      event.preventDefault()
      listRef.value?.focusSearch()
      return
  }
}

onMounted(() => {
  window.addEventListener('keydown', onKey)
  window.addEventListener('focus', onFocus)
  window.addEventListener('correo', onTold)
  syncAccounts(props.accounts)
  if (props.active) loadPending()
})

watch(
  () => props.accounts.map((account) => `${account.email}:${account.state}`).join('|'),
  () => {
    syncAccounts(props.accounts)
    if (props.active) loadPending()
  },
)

watch(
  () => props.active,
  (active) => {
    if (!active) return
    for (const st of Object.values(states)) {
      for (const draft of st.drafts) if (draft.problem?.signIn) draft.problem = null
    }
    loadPending()
  },
)

watch(currentEmail, () => {
  if (props.active) loadPending()
})

watch(hasUnsaved, (value) => {
  void props.api.setUnsaved(value).catch(() => {})
})

onBeforeUnmount(() => {
  window.removeEventListener('keydown', onKey)
  window.removeEventListener('focus', onFocus)
  window.removeEventListener('correo', onTold)
  clearTimeout(searchTimer)
  for (const timer of noticeTimers.values()) clearTimeout(timer)
  noticeTimers.clear()
  releaseFiles(Object.values(states).flatMap((st) => st.drafts))
  if (hasUnsaved.value) void props.api.setUnsaved(false).catch(() => {})
})
</script>

<template>
  <div class="mail" :class="{ 'mail-reading': reading }">
    <Rail
      v-if="currentAccount !== null"
      :account="currentAccount"
      :accounts="props.accounts"
      :folder="currentState?.folder ?? 'inbox'"
      :unread="unreadCount"
      :drafts="draftCount"
      :extras="extras"
      :extras-error="currentState?.boxesError ?? ''"
      @compose="compose"
      @select="selectAccount"
      @folder="changeFolder"
      @reload="refreshActive"
      @add="emit('add')"
      @manage="emit('manage')"
    />

    <section
      v-if="currentAccount !== null && currentState?.signedOut && !localFolder"
      class="mail-signout"
      aria-labelledby="mail-signout-title"
    >
      <div class="mail-signout-card">
        <h2 id="mail-signout-title" class="mail-signout-title">Hay que volver a entrar</h2>
        <p class="mail-signout-text">
          La sesión de {{ currentAccount.email }} ha caducado. Vuelve a entrar para leer tu correo.
        </p>
        <button class="btn btn-primary" type="button" @click="enterCurrent">Volver a entrar</button>
      </div>
    </section>

    <template v-else-if="currentAccount !== null && currentState !== null">
      <LetterList
        ref="listRef"
        :title="listTitle"
        :own="currentState.email"
        :letters="visibleItems"
        :selected-id="currentState.selectedId"
        :query="currentState.query"
        :searching="searching"
        :loading="!localFolder && folderListing?.loaded !== true && (folderListing?.error ?? '') === ''"
        :refreshing="activeListing?.busy === 'refresh'"
        :loaded="localFolder || folderListing?.loaded === true"
        :error="localFolder ? '' : (activeListing?.error || folderListing?.error || '')"
        :total="localFolder || typed !== '' ? null : (folderListing?.total ?? null)"
        :more="!localFolder && activeListing?.loaded === true && activeListing.more"
        :loading-more="activeListing?.busy === 'more'"
        :more-error="activeListing?.moreError ?? ''"
        :empty-message="emptyMessage"
        @select="selectRow"
        @update:query="setQuery"
        @search="searchNow"
        @more="loadMore"
        @refresh="refreshActive"
        @retry="refreshActive"
      />

      <Reader
        ref="readerRef"
        :letter="openLetter"
        :body="openBody"
        :local="openLocal"
        :own="currentState.email"
        :loading="openLoading"
        :error="openError"
        @back="backCurrent"
        @reply="replyCurrent"
        @forward="forwardCurrent"
        @star="starCurrent"
        @unread="unreadCurrent"
        @retry="retryRead"
        @open-link="openLink"
        @save="saveAttachment"
      />
    </template>

    <section v-else class="mail-signout" aria-labelledby="mail-signout-title">
      <div class="mail-signout-card">
        <h2 id="mail-signout-title" class="mail-signout-title">Sin cuentas</h2>
        <p class="mail-signout-text">Añade una cuenta para leer tu correo.</p>
        <button class="btn btn-primary" type="button" @click="emit('add')">Añadir cuenta</button>
      </div>
    </section>

    <div class="mail-notices" role="status" aria-live="polite">
      <div
        v-for="notice in notices"
        :key="notice.id"
        class="mail-notice"
        :class="`mail-notice-${notice.kind}`"
      >
        <span class="mail-notice-text">{{ notice.text }}</span>
        <button
          v-if="notice.kind === 'error'"
          class="btn btn-quiet mail-notice-close"
          type="button"
          @click="dismissNotice(notice.id)"
        >
          Cerrar
        </button>
      </div>
    </div>

    <Composer
      v-if="openDraft !== null"
      :key="openDraft.key"
      :api="props.api"
      :draft="openDraft"
      @close="closeComposer"
      @discard="discardComposer"
      @send="sendDraft(openDraft, $event)"
      @enter="enterFor(openDraft.from)"
    />
  </div>
</template>
