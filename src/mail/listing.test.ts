import assert from 'node:assert/strict'
import { test } from 'node:test'
import type { Letter, Page } from '../api.ts'
import { applyPage, isStale, newListing, nextQuery, prune, type Letters } from './listing.ts'

function letter(id: string, fields: Partial<Letter> = {}): Letter {
  return {
    id, name: 'Vera', address: 'vera@example.org', toName: '', toAddress: '', replyTo: '',
    subject: id, date: 0, preview: '', unread: false, starred: false, ...fields,
  }
}

function page(ids: string[], fields: Partial<Page> = {}): Page {
  return {
    letters: ids.map((id) => letter(id)), kept: [], total: 9, position: `p-${ids.at(-1)}`,
    more: true, ...fields,
  }
}

const none = (): boolean => false

test('las páginas se suman sin repetir y dicen por dónde seguir', () => {
  const list = newListing('inbox', '')
  const letters: Letters = {}
  assert.deepEqual(nextQuery({ mailbox: 'INBOX' }, list, 'load'), { mailbox: 'INBOX' })
  applyPage(list, letters, page(['e', 'd']), 'load', none, null)
  assert.deepEqual(nextQuery({ mailbox: 'INBOX' }, list, 'more'), { mailbox: 'INBOX', after: 'p-d' })
  applyPage(list, letters, page(['d', 'c'], { more: false }), 'more', none, null)
  assert.deepEqual(list.ids, ['e', 'd', 'c'])
  assert.deepEqual([list.loaded, list.more, list.position, list.total], [true, false, 'p-c', 9])
})

test('refrescar conserva lo cargado, quita lo borrado y actualiza las marcas', () => {
  const list = newListing('inbox', '')
  const letters: Letters = {}
  applyPage(list, letters, page(['e', 'd']), 'load', none, null)
  applyPage(list, letters, page(['c', 'b']), 'more', none, null)
  assert.equal(nextQuery({ mailbox: 'INBOX' }, list, 'refresh').again, 'p-b')
  const next = page(['f', 'e'], { kept: [{ id: 'd', unread: true, starred: false }, { id: 'b', unread: false, starred: true }] })
  assert.ok(applyPage(list, letters, next, 'refresh', none, null))
  assert.deepEqual(list.ids, ['f', 'e', 'd', 'b'])
  assert.ok(letters.d?.unread && letters.b?.starred)
})

test('un mensaje desconocido obliga a empezar la lista en vez de dejar un hueco', () => {
  const list = newListing('unread', '')
  const letters: Letters = {}
  applyPage(list, letters, page(['e']), 'load', none, null)
  const next = page(['f'], { kept: [{ id: 'x', unread: true, starred: false }] })
  assert.equal(applyPage(list, letters, next, 'refresh', none, null), false)
  assert.deepEqual([list.ids, Object.keys(letters)], [['e'], ['e']])
})

test('una marca sin confirmar vale más que la foto del servidor', () => {
  const list = newListing('inbox', '')
  const letters: Letters = {}
  applyPage(list, letters, page(['b', 'a']), 'load', none, null)
  for (const id of ['a', 'b']) letters[id]!.starred = true
  const next = page(['b'], { kept: [{ id: 'a', unread: false, starred: false }] })
  applyPage(list, letters, next, 'refresh', () => true, null)
  assert.ok(letters.a?.starred && letters.b?.starred)
})

test('leer un mensaje no lo quita de la vista filtrada mientras está abierto', () => {
  for (const [folder, ids] of [['unread', ['c', 'a']], ['inbox', ['c']]] as const) {
    const list = newListing(folder, '')
    const letters: Letters = {}
    applyPage(list, letters, page(['a']), 'load', none, null)
    applyPage(list, letters, page(['c']), 'refresh', none, 'a')
    assert.deepEqual(list.ids, ids, folder)
  }
})

test('se olvidan los mensajes que ninguna lista usa, salvo el abierto', () => {
  const letters: Letters = { a: letter('a'), b: letter('b'), c: letter('c') }
  const list = newListing('inbox', '')
  list.ids = ['a']
  prune(letters, [list], 'b')
  assert.deepEqual(Object.keys(letters), ['a', 'b'])
})

test('una lista envejece al minuto y la búsqueda viaja en la petición', () => {
  const list = newListing('inbox', 'acta')
  assert.ok(isStale(list, Date.now()))
  list.at = 1_000_000
  assert.ok(!isStale(list, 1_050_000) && isStale(list, 1_070_000))
  assert.equal(nextQuery({ mailbox: 'INBOX' }, list, 'load').text, 'acta')
})
