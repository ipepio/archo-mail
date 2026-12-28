import { readFileSync } from 'node:fs'
import { createRequire } from 'node:module'
import vue from '@vitejs/plugin-vue'
import { defineConfig, type Plugin } from 'vite'

const requireFromMail = createRequire(import.meta.url)
const design = (name: string) => requireFromMail.resolve(`@archo/design-tokens/${name}`)

/** Los tokens de Archo son la única paleta: se traducen de GTK CSS al compilar, no se copian. */
function tokens(): Plugin {
  const id = 'virtual:archo-tokens.css'
  const vars = (file: string) =>
    [...readFileSync(design(file), 'utf8').matchAll(/^@define-color\s+(\w+)\s+([^;]+);/gm)]
      .map(([, name, value]) => `--${name}:${(value ?? '').trim().replace(/@(\w+)/g, 'var(--$1)')}`)
      .join(';')
  return {
    name: 'archo-tokens',
    resolveId: (source) => (source === id ? `\0${id}` : null),
    load(source) {
      if (source !== `\0${id}`) return null
      for (const file of ['tokens.css', 'tokens-light.css']) this.addWatchFile(design(file))
      return `:root{${vars('tokens.css')}}@media (prefers-color-scheme:light){:root{${vars('tokens-light.css')}}}`
    },
  }
}

export default defineConfig({
  plugins: [vue(), tokens()],
  clearScreen: false,
  server: { host: '127.0.0.1', port: 5183, strictPort: true },
  build: { target: 'es2022' },
})
