import assert from 'node:assert/strict'
import { test } from 'node:test'
import { EMAIL_INVALID } from '../flow.ts'
import {
  BODY_EMPTY,
  checkSend,
  recipients,
  TO_EMPTY,
  TO_MANY,
  tooManyRecipients,
  type DraftFields,
} from './compose.ts'

const file = { token: 'c1', name: 'a.txt', size: 12 }

function draft(fields: Partial<DraftFields> = {}): DraftFields {
  return { to: 'vera@example.org', subject: 'Sierra', text: 'Hola', files: [], ...fields }
}

test('una dirección por envío: varias se rechazan y se avisa', () => {
  assert.deepEqual(recipients('a@b.org, c@d.org'), ['a@b.org', 'c@d.org'])
  assert.deepEqual(recipients(' , '), [])
  assert.ok(tooManyRecipients('a@b.org c@d.org'))
  assert.ok(tooManyRecipients('a@b.org;a@b.org'))
  assert.ok(!tooManyRecipients(' vera@example.org '))
  assert.deepEqual(checkSend(draft({ to: 'a@b.org, c@d.org' }), true), { kind: 'error', message: TO_MANY })
})

test('el destinatario se valida con checkEmail', () => {
  assert.deepEqual(checkSend(draft({ to: '   ' }), true), { kind: 'error', message: TO_EMPTY })
  assert.deepEqual(checkSend(draft({ to: 'vera' }), true), { kind: 'error', message: EMAIL_INVALID })
  assert.deepEqual(checkSend(draft({ to: 'vera@example' }), true), { kind: 'error', message: EMAIL_INVALID })
})

test('hace falta texto o algún adjunto', () => {
  assert.deepEqual(checkSend(draft({ text: '  \n ' }), true), { kind: 'error', message: BODY_EMPTY })
  assert.deepEqual(checkSend(draft({ text: '', files: [file] }), true).kind, 'ready')
})

test('sin asunto pide confirmación una sola vez', () => {
  const blank = draft({ subject: '   ' })
  assert.deepEqual(checkSend(blank, false), { kind: 'confirm-subject' })
  assert.deepEqual(checkSend(blank, true), { kind: 'ready', to: 'vera@example.org', subject: '' })
})

test('listo: limpia la dirección y el asunto', () => {
  assert.deepEqual(checkSend(draft({ to: ' vera@example.org ', subject: '  Sierra ' }), false), {
    kind: 'ready',
    to: 'vera@example.org',
    subject: 'Sierra',
  })
})
