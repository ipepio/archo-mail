import assert from 'node:assert/strict'
import { test } from 'node:test'
import type { Letter } from './api.ts'
import { forwardDraft, isEmpty, newDraft, replyDraft } from './draft.ts'

const letter: Letter = {
  id: '1.2.3', name: 'Vera', address: 'vera@example.org', toName: '', toAddress: 'ana@example.org', replyTo: '', subject: 'Sierra',
  date: 1_766_900_000, preview: '', unread: true, starred: false,
}

test('responder cita el texto y conserva el hilo', () => {
  const draft = replyDraft('ana@example.org', letter, { text: 'Hola\n> antes\n', files: [] })
  assert.equal(draft.to, 'vera@example.org')
  assert.equal(draft.subject, 'Re: Sierra')
  assert.equal(draft.inReplyTo, '1.2.3')
  assert.match(draft.text, /Vera escribió:\n> Hola\n>> antes\n$/)
  assert.ok(draft.text.startsWith('\n\n'))
})

test('responder usa Reply-To y no repite el prefijo', () => {
  const draft = replyDraft('a@example.org', { ...letter, replyTo: 'lista@example.org', subject: 're: Sierra' }, { text: '', files: [] })
  assert.equal(draft.to, 'lista@example.org')
  assert.equal(draft.subject, 're: Sierra')
})

test('responder a un mensaje propio escribe a quien lo recibió', () => {
  const own = { ...letter, address: 'Ana@example.org', toAddress: 'vera@example.org' }
  assert.equal(replyDraft('ana@example.org', own, { text: '', files: [] }).to, 'vera@example.org')
})

test('reenviar lleva adjuntos y no se cuela en el hilo original', () => {
  const file = { token: 'c1', name: 'a.txt', size: 3 }
  const draft = forwardDraft('ana@example.org', letter, { text: 'Hola', files: [] }, [file])
  assert.deepEqual([draft.to, draft.subject, draft.inReplyTo], ['', 'Fwd: Sierra', null])
  assert.deepEqual(draft.files, [file])
})

test('solo un borrador sin nada escrito está vacío', () => {
  assert.ok(isEmpty(newDraft('a@example.org')))
  assert.ok(!isEmpty(newDraft('a@example.org', { subject: 'x' })))
  assert.notEqual(newDraft('a').key, newDraft('a').key)
})
