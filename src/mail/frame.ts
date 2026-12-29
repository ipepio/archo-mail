/** El HTML de un mensaje se ve en un marco servido por Rust; aquí solo se compone su dirección. */

export interface Look {
  dark: boolean
  narrow: boolean
  ink: string
  link: string
  paper: string
}

/** `images`: pedir también las imágenes que están en otros servidores. */
export function frameUrl(url: string, images: boolean, look: Look): string {
  const query = new URLSearchParams({ tinta: look.ink, enlace: look.link, papel: look.paper })
  if (look.dark) query.set('oscuro', '1')
  if (look.narrow) query.set('estrecho', '1')
  if (images) query.set('imagenes', '1')
  return `${url}?${query}`
}

/** Los tokens ya resueltos: el documento del marco no ve las variables de esta página. */
export function currentLook(dark: boolean, narrow: boolean): Look {
  const style = getComputedStyle(document.documentElement)
  const token = (name: string): string => style.getPropertyValue(`--archo_${name}`).trim()
  return {
    dark,
    narrow,
    ink: token('text_primary'),
    link: token('accent_text'),
    paper: token('settings_card'),
  }
}
