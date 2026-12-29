import assert from 'node:assert/strict'
import { test } from 'node:test'
import type { Letter, ServerFolder } from '../api.ts'
import {
  avatarTone,
  correspondent,
  formatShortDate,
  shownName,
  extraFolders,
  folderTitle,
  formatDate,
  formatSize,
  inFolder,
  initials,
  linkify,
  normalize,
  problemOf,
  searchLetters,
  sourceOf,
  unmatchedSent,
} from './mailbox.ts'

function letter(overrides: Partial<Letter> = {}): Letter {
  return {
    id: '1',
    name: 'Vera Molina',
    address: 'vera@example.org',
    toName: '',
    toAddress: 'ana@example.org',
    replyTo: '',
    subject: 'Escapada a la sierra',
    date: 1_700_000_000,
    preview: 'Quedamos a las nueve en la estación.',
    unread: false,
    starred: false,
    ...overrides,
  }
}

test('las carpetas filtran por no leído y destacado sin tocar Recibidos', () => {
  const letters = [
    letter({ id: 'a', unread: true, starred: false }),
    letter({ id: 'b', unread: false, starred: true }),
    letter({ id: 'c', unread: true, starred: true }),
  ]
  assert.deepEqual(letters.filter((item) => inFolder(item, 'inbox')).map((item) => item.id), ['a', 'b', 'c'])
  assert.deepEqual(letters.filter((item) => inFolder(item, 'unread')).map((item) => item.id), ['a', 'c'])
  assert.deepEqual(letters.filter((item) => inFolder(item, 'starred')).map((item) => item.id), ['b', 'c'])
})

test('la búsqueda ignora mayúsculas y acentos en todos los campos', () => {
  const letters = [
    letter({ id: 'a', subject: 'Cámara de fotos' }),
    letter({ id: 'b', name: 'Irene Costa', address: 'irene@example.org' }),
    letter({ id: 'c', preview: 'Mañana por la tarde' }),
  ]
  assert.equal(normalize('CÁMARA'), 'camara')
  for (const [query, ids] of [['COSTA', ['b']], ['IRENE@', ['b']], ['manana', ['c']], ['noche', []]] as const) {
    assert.deepEqual(searchLetters(letters, query).map((item) => item.id), ids, query)
  }
  assert.deepEqual(searchLetters(letters, '  camara ').map((item) => item.id), ['a'])
  assert.equal(searchLetters(letters, '   ').length, 3)
})

test('la fecha muestra hora hoy, «ayer», día y mes o el año', () => {
  const now = new Date(2026, 11, 28, 18, 30)
  const today = new Date(2026, 11, 28, 9, 5).getTime() / 1000
  const yesterday = new Date(2026, 11, 27, 23, 0).getTime() / 1000
  const thisYear = new Date(2026, 2, 4, 12, 0).getTime() / 1000
  const older = new Date(2025, 4, 17, 12, 0).getTime() / 1000
  assert.equal(formatDate(today, now), '09:05')
  assert.equal(formatDate(yesterday, now), 'ayer')
  assert.equal(formatDate(thisYear, now), '4 mar')
  assert.equal(formatDate(older, now), '17 may 2025')
})

test('las iniciales salen del nombre o de la dirección y el tono es estable', () => {
  assert.equal(initials('Vera Molina'), 'VM')
  assert.equal(initials('María de los Ángeles Fernández de la Vega'), 'MV')
  assert.equal(initials('Vera'), 'V')
  assert.equal(initials('', 'irene@example.org'), 'I')
  assert.equal(initials('   '), '?')
  const tone = avatarTone('vera@example.org')
  assert.ok(tone >= 0 && tone <= 3)
  assert.equal(avatarTone('vera@example.org'), tone)
})

test('los enlaces http y https se separan sin la puntuación final', () => {
  const text = 'Mira https://example.org/ruta/sierra, y también http://example.org/a?b=1).\nGracias'
  assert.deepEqual(linkify(text), [
    { kind: 'text', text: 'Mira ' },
    { kind: 'link', text: 'https://example.org/ruta/sierra', url: 'https://example.org/ruta/sierra' },
    { kind: 'text', text: ', y también ' },
    { kind: 'link', text: 'http://example.org/a?b=1', url: 'http://example.org/a?b=1' },
    { kind: 'text', text: ').\nGracias' },
  ])
  assert.deepEqual(linkify('Sin enlaces, solo texto.'), [
    { kind: 'text', text: 'Sin enlaces, solo texto.' },
  ])
  assert.equal(linkify('(https://example.org/wiki/Sierra_(Madrid)).')[1]?.text, 'https://example.org/wiki/Sierra_(Madrid)')
  assert.deepEqual(linkify('https://example.org'), [
    { kind: 'link', text: 'https://example.org', url: 'https://example.org' },
  ])
})

test('el tamaño de archivo se muestra legible', () => {
  assert.equal(formatSize(0), '0 B')
  assert.equal(formatSize(512), '512 B')
  assert.equal(formatSize(1480), '1,4 kB')
  assert.equal(formatSize(20 * 1024), '20 kB')
  assert.equal(formatSize(3 * 1024 * 1024), '3 MB')
  assert.equal(formatSize(1024 * 1024 * 1024), '1 GB')
})

const boxes: ServerFolder[] = [
  { path: 'INBOX', name: 'INBOX', kind: 'inbox' },
  { path: 'Trabajo', name: 'Trabajo', kind: 'other' },
  { path: '[Gmail]/Papelera', name: '[Gmail] / Papelera', kind: 'trash' },
  { path: '[Gmail]/Todos', name: '[Gmail] / Todos', kind: 'all' },
  { path: '[Gmail]/Destacados', name: '[Gmail] / Destacados', kind: 'starred' },
  { path: '[Gmail]/Enviados', name: '[Gmail] / Enviados', kind: 'sent' },
  { path: 'Casa', name: 'Casa', kind: 'other' },
  { path: 'Sent', name: 'Sent', kind: 'sent' },
]

test('todas las carpetas del servidor se alcanzan una sola vez', () => {
  assert.deepEqual(extraFolders(boxes).map((item) => [item.key, item.title]), [
    ['box:[Gmail]/Todos', 'Todo el correo'],
    ['box:[Gmail]/Papelera', 'Papelera'],
    ['box:Casa', 'Casa'],
    // Una segunda carpeta de enviados no se pierde detrás de la vista fija.
    ['box:Sent', 'Sent'],
    ['box:Trabajo', 'Trabajo'],
  ])
  assert.equal(folderTitle('box:[Gmail]/Todos', boxes), 'Todo el correo')
  assert.deepEqual(extraFolders([]), [])
})

test('cada vista sabe qué carpeta del servidor pedir', () => {
  assert.deepEqual(sourceOf('inbox', []), { mailbox: 'INBOX' })
  assert.deepEqual(sourceOf('unread', boxes), { mailbox: 'INBOX', unread: true })
  // Los destacados pueden estar archivados: se buscan en todo el correo si existe.
  assert.deepEqual(sourceOf('starred', boxes), { mailbox: '[Gmail]/Todos', starred: true })
  assert.deepEqual(sourceOf('starred', []), { mailbox: 'INBOX', starred: true })
  assert.deepEqual(sourceOf('sent', boxes), { mailbox: '[Gmail]/Enviados' })
  assert.equal(sourceOf('sent', []), null)
  assert.equal(sourceOf('drafts', boxes), null)
  assert.deepEqual(sourceOf('box:a/b', boxes), { mailbox: 'a/b' })
})

test('en lo enviado cuenta el destinatario', () => {
  const sent = letter({ address: 'Ana@example.org', toName: 'Luis', toAddress: 'luis@example.org' })
  assert.deepEqual(correspondent(sent, 'ana@example.org'), {
    name: 'Luis', address: 'luis@example.org', outgoing: true,
  })
  const note = letter({ address: 'ana@example.org', toAddress: 'ana@example.org' })
  assert.equal(correspondent(note, 'ana@example.org').outgoing, false)
  assert.equal(correspondent(letter(), 'ana@example.org').name, 'Vera Molina')
})

test('lo enviado se ve una vez, lo guarde o no el servidor', () => {
  const local = [
    letter({ id: 'sent-1', subject: 'Uno', toAddress: 'luis@example.org' }),
    letter({ id: 'sent-2', subject: 'Dos', toAddress: 'luis@example.org' }),
  ]
  const server = [letter({ id: 's', subject: 'Uno', toAddress: 'Luis@example.org', date: 1_700_000_050 })]
  assert.deepEqual(unmatchedSent(local, server).map((item) => item.id), ['sent-2'])
  const old = [letter({ id: 's', subject: 'Uno', toAddress: 'luis@example.org', date: 1_600_000_000 })]
  assert.equal(unmatchedSent(local, old).length, 2)
})

test('problemOf lee texto, Error y Trouble con signIn', () => {
  assert.deepEqual(problemOf('Fallo de red'), { message: 'Fallo de red', signIn: false })
  assert.deepEqual(problemOf(new Error('No hay conexión')), { message: 'No hay conexión', signIn: false })
  assert.deepEqual(problemOf({ message: 'Vuelve a entrar', signIn: true }), {
    message: 'Vuelve a entrar',
    signIn: true,
  })
  assert.deepEqual(problemOf(null), { message: 'No se pudo completar. Inténtalo otra vez.', signIn: false })
})

test('siempre se dice quién envía, aunque el mensaje no lo cuente', () => {
  const person = (name: string, address: string, outgoing = false) => shownName({ name, address, outgoing })
  assert.equal(person('Vera Molina', 'vera@example.org'), 'Vera Molina')
  assert.equal(person(' ', 'vera@example.org'), 'vera@example.org')
  assert.equal(person('', '', false), '(Sin remitente)')
  assert.equal(person('Vera', 'vera@example.org', true), 'Para Vera')
  assert.equal(person('', '', true), '(Sin destinatario)')
})

test('la fecha del lector cabe junto al remitente', () => {
  const at = new Date(2026, 11, 28, 9, 5).getTime() / 1000
  assert.equal(formatShortDate(at), '28 dic 2026, 09:05')
  assert.equal(formatShortDate(Number.NaN), '')
})
