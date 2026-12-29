import assert from 'node:assert/strict'
import { test } from 'node:test'
import { frameUrl } from './frame.ts'

const look = { dark: false, narrow: false, ink: '#1a2234', link: '#235ad4', paper: '#ffffff' }

test('las imágenes de otros servidores solo se piden si se indica', () => {
  const blocked = new URL(frameUrl('mensaje://localhost/7/', false, look))
  assert.equal(blocked.pathname, '/7/')
  assert.equal(blocked.searchParams.get('imagenes'), null)
  assert.equal(blocked.searchParams.get('tinta'), '#1a2234')
  assert.equal(blocked.searchParams.get('oscuro'), null)
  const shown = new URL(frameUrl('mensaje://localhost/7/', true, { ...look, dark: true }))
  assert.equal(shown.searchParams.get('imagenes'), '1')
  assert.equal(shown.searchParams.get('oscuro'), '1')
})
