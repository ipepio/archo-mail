/** Geometría pura del redactor flotante, anclado abajo a la derecha del huésped `.mail`. */

export interface Size {
  width: number
  height: number
}

/** Desplazamiento del tirador: positivo (derecha/abajo) encoge la ventana. */
export interface Delta {
  dx: number
  dy: number
}

export const MARGIN = 16
export const DEFAULT_SIZE: Size = { width: 520, height: 480 }
export const MIN_SIZE: Size = { width: 360, height: 340 }
/** Por debajo de este ancho el flotante ocupa todo lo que deja la barra lateral. */
export const NARROW = 620
export const STEP = 16
export const STEP_LARGE = 64

/** Ancho de la barra lateral: acepta `240px`; cualquier otra cosa vale 0. */
export function parsePx(text: string): number {
  const value = Number.parseFloat(text.trim())
  return Number.isFinite(value) && value > 0 ? value : 0
}

export function isNarrow(width: number): boolean {
  return width < NARROW
}

export function step(large: boolean): number {
  return large ? STEP_LARGE : STEP
}

/** Flechas del tirador: la izquierda y la de arriba agrandan (el tirador está arriba a la izquierda). */
export function arrowDelta(key: string, large: boolean): Delta | null {
  const amount = step(large)
  switch (key) {
    case 'ArrowLeft':
      return { dx: -amount, dy: 0 }
    case 'ArrowRight':
      return { dx: amount, dy: 0 }
    case 'ArrowUp':
      return { dx: 0, dy: -amount }
    case 'ArrowDown':
      return { dx: 0, dy: amount }
    default:
      return null
  }
}

function positive(value: number): number {
  return Number.isFinite(value) ? Math.max(0, value) : 0
}

/** Espacio que puede ocupar el redactor dentro de la ventana, descontando la barra lateral. */
export function spaceFor(width: number, height: number, rail: number): Size {
  const hostWidth = positive(width)
  const hostHeight = positive(height)
  const side = isNarrow(hostWidth) ? 0 : MARGIN
  return {
    width: Math.max(0, Math.round(hostWidth - positive(rail) - 2 * side)),
    height: Math.max(0, Math.round(hostHeight - 2 * MARGIN)),
  }
}

function clampAxis(value: number, min: number, max: number): number {
  const wanted = Number.isFinite(value) ? Math.round(value) : min
  const limit = Math.max(0, Math.round(positive(max)))
  return Math.max(0, Math.min(Math.max(wanted, min), limit))
}

/** Limita a mínimos y espacio; si no cabe, gana el espacio. Sin negativos. */
export function fit(size: Size, space: Size): Size {
  return {
    width: clampAxis(size.width, MIN_SIZE.width, space.width),
    height: clampAxis(size.height, MIN_SIZE.height, space.height),
  }
}

function shrink(size: number, delta: number): number {
  const base = Number.isFinite(size) ? Math.round(size) : 0
  const value = Number.isNaN(delta) ? 0 : Math.round(Math.max(-Number.MAX_SAFE_INTEGER, Math.min(Number.MAX_SAFE_INTEGER, delta)))
  return Math.max(0, base - value)
}

/** `dx`/`dy` son desplazamientos totales del tirador; positivos encogen. */
export function drag(size: Size, dx: number, dy: number, space: Size): Size {
  return fit({ width: shrink(size.width, dx), height: shrink(size.height, dy) }, space)
}

/**
 * Como `drag`, pero mover un solo eje no olvida el tamaño preferido del otro
 * cuando la ventana está temporalmente encogida.
 */
export function resize(size: Size, dx: number, dy: number, space: Size): Size {
  const next = drag(fit(size, space), dx, dy, space)
  return {
    width: dx === 0 && Number.isFinite(size.width) ? size.width : next.width,
    height: dy === 0 && Number.isFinite(size.height) ? size.height : next.height,
  }
}
