import assert from 'node:assert/strict'
import { test } from 'node:test'
import {
  arrowDelta,
  DEFAULT_SIZE,
  drag,
  fit,
  isNarrow,
  MIN_SIZE,
  MARGIN,
  parsePx,
  resize,
  spaceFor,
  step,
  type Size,
} from './geometry.ts'

const size = (width: number, height: number): Size => ({ width, height })

test('el tamaño inicial es 520 × 480 y el mínimo 360 × 340', () => {
  assert.deepEqual(DEFAULT_SIZE, size(520, 480))
  assert.deepEqual(MIN_SIZE, size(360, 340))
})

test('fit respeta mínimos y espacio, y da prioridad al espacio', () => {
  assert.deepEqual(fit(size(10, 10), size(1200, 800)), size(360, 340))
  assert.deepEqual(fit(size(5000, 5000), size(1200, 800)), size(1200, 800))
  assert.deepEqual(fit(size(500, 400), size(300, 200)), size(300, 200))
  assert.deepEqual(fit(DEFAULT_SIZE, size(-10, -5)), size(0, 0))
})

test('el espacio descuenta la barra lateral y los márgenes', () => {
  assert.deepEqual(spaceFor(1200, 800, 240), size(1200 - 240 - 2 * MARGIN, 800 - 2 * MARGIN))
  assert.deepEqual(spaceFor(1200, 800, 0), size(1200 - 2 * MARGIN, 800 - 2 * MARGIN))
})

test('en ventanas estrechas el flotante usa todo el ancho salvo la barra lateral', () => {
  const narrow = spaceFor(560, 700, 200)
  assert.ok(isNarrow(560))
  assert.ok(!isNarrow(620))
  assert.deepEqual(narrow, size(360, 700 - 2 * MARGIN))
  assert.deepEqual(spaceFor(560, 700, 9999), size(0, 700 - 2 * MARGIN))
})

test('arrastrar encoge con deltas positivos y agranda con negativos', () => {
  const origin = DEFAULT_SIZE
  assert.deepEqual(drag(origin, 40, 20, size(1200, 800)), size(480, 460))
  assert.deepEqual(drag(origin, -60, -10, size(1200, 800)), size(580, 490))
})

test('arrastrar respeta límites y el tamaño de la ventana', () => {
  const origin = DEFAULT_SIZE
  assert.deepEqual(drag(origin, 1000, 1000, size(1200, 800)), size(360, 340))
  const full = size(1200, 800)
  assert.deepEqual(drag(origin, -1000, -1000, full), full)
  const tiny = size(200, 100)
  assert.deepEqual(drag(origin, -1000, -1000, tiny), tiny)
})

test('mover un eje no olvida el tamaño preferido del otro', () => {
  const saved = size(800, 600)
  const available = size(450, 450)
  assert.deepEqual(resize(saved, 0, 20, available), size(800, 430))
  assert.deepEqual(resize(saved, 40, 0, available), size(410, 600))
})

test('deltas extremos o no finitos no rompen el tamaño', () => {
  const origin = DEFAULT_SIZE
  const available = size(1200, 800)
  for (const delta of [Number.NaN, Number.MAX_VALUE, -Number.MAX_VALUE]) {
    const result = drag(origin, delta, delta, available)
    assert.ok(result.width >= MIN_SIZE.width && result.width <= available.width)
    assert.ok(result.height >= MIN_SIZE.height && result.height <= available.height)
  }
  assert.deepEqual(drag(origin, Number.POSITIVE_INFINITY, Number.NEGATIVE_INFINITY, available), size(360, 800))
  assert.deepEqual(drag(origin, Number.NaN, Number.NaN, available), origin)
})

test('las flechas mueven 16 px y 64 px con Mayús, y agrandan hacia la izquierda', () => {
  assert.equal(step(false), 16)
  assert.equal(step(true), 64)
  assert.deepEqual(arrowDelta('ArrowLeft', false), { dx: -16, dy: 0 })
  assert.deepEqual(arrowDelta('ArrowRight', true), { dx: 64, dy: 0 })
  assert.deepEqual(arrowDelta('ArrowUp', false), { dx: 0, dy: -16 })
  assert.deepEqual(arrowDelta('ArrowDown', true), { dx: 0, dy: 64 })
  assert.equal(arrowDelta('Home', false), null)
  assert.equal(arrowDelta('a', true), null)
})

test('el ancho de la barra lateral se lee de una longitud CSS', () => {
  assert.equal(parsePx(' 240px '), 240)
  assert.equal(parsePx('0px'), 0)
  assert.equal(parsePx(''), 0)
  assert.equal(parsePx('auto'), 0)
  assert.equal(parsePx('-20px'), 0)
})
