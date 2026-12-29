import assert from 'node:assert/strict'
import { test } from 'node:test'
import type { Found, Report, Saved } from './api.ts'
import {
  EMAIL_EMPTY,
  EMAIL_INVALID,
  SIGN_IN_NOTE,
  accountState,
  appPasswordSteps,
  checkEmail,
  cleanEmail,
  errorText,
  isCancelledError,
  missingServiceDetail,
  missingServiceTitle,
  planAccess,
  planAppPassword,
  planService,
  providerName,
  inboxMessages,
  resultChecks,
  signInButton,
  statusText,
} from './flow.ts'

function found(overrides: Partial<Found> = {}): Found {
  return {
    name: 'Correo de ejemplo',
    access: 'password',
    imap: 'imap.example.org',
    smtp: 'smtp.example.org',
    starttls: true,
    help: null,
    ...overrides,
  }
}

test('checkEmail exige una dirección mínimamente completa', () => {
  assert.equal(checkEmail(''), EMAIL_EMPTY)
  assert.equal(checkEmail('   '), EMAIL_EMPTY)
  assert.equal(checkEmail('ana'), EMAIL_INVALID)
  assert.equal(checkEmail('ana@'), EMAIL_INVALID)
  assert.equal(checkEmail('@gmail.com'), EMAIL_INVALID)
  assert.equal(checkEmail('ana@gmail'), EMAIL_INVALID)
  assert.equal(checkEmail('ana@gmail.'), EMAIL_INVALID)
  assert.equal(checkEmail('ana@gmail..com'), null)
  assert.equal(checkEmail('ana@a@b.com'), EMAIL_INVALID)
  assert.equal(checkEmail('ana gmail@gmail.com'), EMAIL_INVALID)
  assert.equal(checkEmail('ana@gmail.com'), null)
  assert.equal(checkEmail('  ana@empresa.example  '), null)
  assert.equal(cleanEmail('  ana@gmail.com  '), 'ana@gmail.com')
})

test('Google registrado propone continuar en el navegador', () => {
  const plan = planAccess(found({ name: 'Gmail', access: 'google' }), ['google'])
  assert.equal(plan.kind, 'service')
  if (plan.kind !== 'service') return
  assert.equal(plan.title, 'Gmail')
  assert.equal(plan.button, 'Continuar con Google')
  assert.equal(signInButton('google'), 'Continuar con Google')
  assert.equal(signInButton('microsoft'), 'Continuar con Microsoft')
  assert.equal(plan.note, SIGN_IN_NOTE)
  assert.match(plan.note, /navegador/)
  assert.match(plan.note, /contraseña/)
})

test('Sin registro, Google y Microsoft explican el registro y no ofrecen botón roto', () => {
  const google = planAccess(found({ name: 'Gmail', access: 'google' }), [])
  assert.equal(google.kind, 'missing')
  if (google.kind !== 'missing') return
  assert.equal(google.title, missingServiceTitle('google'))
  assert.match(google.title, /Falta registrar Correo en Google/)
  assert.match(google.detail, /Consulta el README de Correo para registrarlo/)
  assert.equal(google.detail, missingServiceDetail('google'))
  assert.equal(google.appPassword, true)

  const microsoft = planAccess(found({ name: 'Outlook', access: 'microsoft' }), [])
  assert.equal(microsoft.kind, 'missing')
  if (microsoft.kind !== 'missing') return
  assert.match(microsoft.title, /Falta registrar Correo en Microsoft/)
  assert.equal(microsoft.appPassword, false)
})

test('planService elige el nombre y distingue el servicio registrado', () => {
  const plan = planService('microsoft', ['microsoft'], 'Trabajo')
  assert.equal(plan.kind, 'service')
  if (plan.kind !== 'service') return
  assert.equal(plan.title, 'Trabajo')
  assert.equal(plan.button, 'Continuar con Microsoft')
})

test('Contraseña de aplicación: pasos numerados y página de ayuda', () => {
  const plan = planAccess(
    found({ name: 'iCloud', access: 'app_password', help: 'https://support.apple.com/en-us/102525' }),
    [],
  )
  assert.equal(plan.kind, 'app_password')
  if (plan.kind !== 'app_password') return
  assert.equal(plan.title, 'iCloud')
  assert.equal(plan.helpLabel, 'Abrir la página de iCloud')
  assert.equal(plan.secretLabel, 'Contraseña de aplicación')
  assert.deepEqual(plan.steps, appPasswordSteps('iCloud'))
  assert.equal(plan.steps.length, 3)
  assert.match(plan.steps[0] ?? '', /página de iCloud/)

  const sinAyuda = planAppPassword('Gmail', null)
  assert.equal(sinAyuda.kind, 'app_password')
  if (sinAyuda.kind !== 'app_password') return
  assert.equal(sinAyuda.helpLabel, null)
  assert.deepEqual(sinAyuda.steps, appPasswordSteps('Gmail'))
})

test('Bridge explica Proton Mail Bridge y pide la contraseña de Bridge', () => {
  const plan = planAccess(
    found({ name: 'Proton Mail', access: 'bridge', help: 'https://proton.me/support/bridge' }),
    [],
  )
  assert.equal(plan.kind, 'bridge')
  if (plan.kind !== 'bridge') return
  assert.match(plan.detail, /Proton Mail Bridge/)
  assert.match(plan.detail, /instalado y abierto/)
  assert.equal(plan.helpLabel, 'Abrir la página de Proton Mail Bridge')
  assert.equal(plan.secretLabel, 'Contraseña de Bridge')
})

test('Contraseña normal Pide la contraseña de la cuenta', () => {
  const plan = planAccess(found({ name: 'Correo de ejemplo', access: 'password' }), [])
  assert.equal(plan.kind, 'password')
  if (plan.kind !== 'password') return
  assert.equal(plan.secretLabel, 'Contraseña')
  assert.match(plan.detail, /comprobaremos/)
})

test('Dominio desconocido ofrece dos atajos y el formulario manual', () => {
  const plan = planAccess(null, ['google'])
  assert.equal(plan.kind, 'unknown')
  if (plan.kind !== 'unknown') return
  assert.deepEqual(plan.shortcuts, [
    { service: 'google', label: 'Es de Google' },
    { service: 'microsoft', label: 'Es de Microsoft' },
  ])
})

test('providerName usa el nombre del proveedor o el dominio', () => {
  assert.equal(providerName('ana@example.org', found({ name: 'Correo de ejemplo' })), 'Correo de ejemplo')
  assert.equal(providerName('ana@empresa.example', null), 'empresa.example')
  assert.equal(providerName('sin-arroba', null), 'Correo')
})

test('statusText describe cada espera', () => {
  assert.equal(statusText(''), '')
  assert.match(statusText('discover'), /Buscando/)
  assert.match(statusText('connect'), /Conectando/)
  assert.equal(statusText('signin'), 'Termina de iniciar sesión en el navegador')
  assert.match(statusText('accounts'), /Cargando/)
  assert.match(statusText('forget'), /Quitando/)
  assert.match(statusText('help'), /Abriendo/)
})

test('inboxMessages cuenta bien singular, plural y vacío', () => {
  assert.equal(inboxMessages(0), 'Recibidos está vacío')
  assert.equal(inboxMessages(1), '1 mensaje en Recibidos')
  assert.equal(inboxMessages(12345), '12.345 mensajes en Recibidos')
})

test('resultChecks resume recibir, enviar y guardar la sesión', () => {
  const bien: Report = { email: 'ana@example.org', messages: 9, send: null, remembered: null }
  const checks = resultChecks(bien)
  assert.deepEqual(
    checks.map((c) => [c.key, c.ok, c.status]),
    [
      ['receive', true, 'Correcto'],
      ['send', true, 'Correcto'],
      ['remembered', true, 'Correcto'],
    ],
  )
  assert.equal(checks[0]?.detail, '9 mensajes en Recibidos')
  assert.match(checks[1]?.detail ?? '', /enviar/)
  assert.match(checks[2]?.detail ?? '', /entrar/)

  const avisos: Report = {
    email: 'ana@outlook.com',
    messages: 1,
    send: 'El servidor rechazó el permiso para enviar.',
    remembered: 'No se pudo guardar la sesión en el llavero.',
  }
  const conAviso = resultChecks(avisos)
  assert.equal(conAviso[0]?.detail, '1 mensaje en Recibidos')
  assert.equal(conAviso[1]?.ok, false)
  assert.equal(conAviso[1]?.status, 'Aviso')
  assert.equal(conAviso[1]?.detail, avisos.send)
  assert.equal(conAviso[2]?.ok, false)
  assert.equal(conAviso[2]?.status, 'Aviso')
  assert.equal(conAviso[2]?.detail, avisos.remembered)
})

test('accountState distingue conectada y sesión pendiente', () => {
  const lista: Saved = {
    email: 'ana@example.org',
    provider: 'Correo de ejemplo',
    state: 'ready',
    found: {
      name: 'Correo de ejemplo',
      access: 'password',
      imap: 'imap.example.org',
      smtp: 'smtp.example.org',
      starttls: true,
      help: null,
    },
  }
  assert.deepEqual(accountState(lista), { label: 'Conectada', ok: true })
  const caducada: Saved = { ...lista, state: 'signed_out' }
  assert.deepEqual(accountState(caducada), { label: 'Hay que volver a entrar', ok: false })
})

test('errorText lee textos en español y reconoce la cancelación', () => {
  assert.equal(errorText('No se pudo conectar.'), 'No se pudo conectar.')
  assert.equal(errorText(new Error('No se pudo abrir el navegador.')), 'No se pudo abrir el navegador.')
  assert.equal(errorText(undefined), 'No se pudo completar. Inténtalo otra vez.')
  assert.equal(errorText('   '), 'No se pudo completar. Inténtalo otra vez.')
  assert.equal(isCancelledError('Se ha cancelado el inicio de sesión.'), true)
  assert.equal(isCancelledError(new Error('Inicio de sesión cancelado')), true)
  assert.equal(isCancelledError('No se pudo conectar.'), false)
})
