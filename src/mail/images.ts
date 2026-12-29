/** Imágenes de otros servidores: pedirlas avisa a quien envía, así que decide la persona. */
import { reactive, ref, watch } from 'vue'

const KEY = 'imagenes-remotas'

function stored(): boolean {
  try {
    return localStorage.getItem(KEY) === 'siempre'
  } catch {
    return false
  }
}

export const alwaysImages = ref(stored())

watch(alwaysImages, (always) => {
  try {
    if (always) localStorage.setItem(KEY, 'siempre')
    else localStorage.removeItem(KEY)
  } catch {
    // Sin almacenamiento, la elección dura hasta cerrar la app.
  }
})

/** Mensajes en los que se han pedido en esta sesión. */
export const allowedImages = reactive(new Set<string>())
