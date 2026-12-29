/** La web es estática y no pasa por Vite: esto evita que sus colores se separen de los tokens de Archo. */
import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { createRequire } from 'node:module'
import { test } from 'node:test'

const design = createRequire(import.meta.url)
const css = readFileSync(new URL('../web/estilo.css', import.meta.url), 'utf8')
const [light = '', dark = ''] = [...css.matchAll(/:root \{([^}]*)\}/g)].map((match) => match[1] ?? '')

for (const [mode, block, file] of [
  ['claro', light, 'tokens-light.css'],
  ['oscuro', dark, 'tokens.css'],
] as const) {
  test(`la web usa los tokens de Archo en modo ${mode}`, () => {
    const tokens = readFileSync(design.resolve(`@archo/design-tokens/${file}`), 'utf8')
    const colors = [...block.matchAll(/--([\w-]+): ([^;]+);/g)]
    assert.ok(colors.length > 10)
    for (const [, name = '', value] of colors) {
      const token = `archo_${name.replaceAll('-', '_')}`
      const found = new RegExp(`^@define-color\\s+${token}\\s+([^;]+);`, 'm').exec(tokens)
      assert.equal(value, found?.[1], token)
    }
  })
}
