<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, ref, useId, watch } from 'vue'
import type { Api, Outgoing } from '../api.ts'
import type { Draft } from '../draft.ts'
import { isEmpty } from '../draft.ts'
import {
  arrowDelta,
  DEFAULT_SIZE,
  fit,
  isNarrow,
  parsePx,
  resize,
  spaceFor,
  type Size,
} from './geometry.ts'
import {
  checkSend,
  SENDING,
  TO_MANY,
  tooManyRecipients,
} from './compose.ts'
import { formatSize, problemOf } from '../mail/mailbox.ts'

/** `draft` es del padre: el redactor lo edita en el sitio. El padre envía y anota el resultado
 *  en el borrador, así que cerrar o cambiar de ventana no pierde la respuesta del servidor. */
const props = defineProps<{ api: Api; draft: Draft }>()
const emit = defineEmits<{ close: []; discard: []; send: [message: Outgoing]; enter: [] }>()

type Presentation = 'float' | 'max' | 'mini' | 'full'
type Asking = 'subject' | 'discard' | null

const uid = useId()
const titleId = `${uid}-title`
const toId = `${uid}-to`
const toNoteId = `${uid}-to-note`
const subjectId = `${uid}-subject`
const askId = `${uid}-ask`

const root = ref<HTMLElement | null>(null)
const panel = ref<HTMLElement | null>(null)
const toInput = ref<HTMLInputElement | null>(null)
const textArea = ref<HTMLTextAreaElement | null>(null)
const grip = ref<HTMLButtonElement | null>(null)
const strip = ref<HTMLButtonElement | null>(null)
const alertBox = ref<HTMLElement | null>(null)
const confirmBox = ref<HTMLElement | null>(null)

const presentation = ref<Presentation>('float')
/** A dónde vuelven minimizar y pantalla completa. */
const beforeMini = ref<Presentation>('float')
const beforeFull = ref<Presentation>('float')

/** Tamaño elegido por la persona; el visible lo limita el espacio disponible. */
const preferred = ref<Size>({ ...DEFAULT_SIZE })
const host = ref<Size>({ width: 1024, height: 768 })
const rail = ref(0)
const narrow = computed(() => isNarrow(host.value.width))
const space = computed(() => spaceFor(host.value.width, host.value.height, rail.value))
const size = computed(() => fit(preferred.value, space.value))

const sending = computed(() => props.draft.sending)
/** El selector de archivos es otra ventana: mientras está abierto no se envía a medias. */
const picking = ref(false)
const asking = ref<Asking>(null)
const dragging = ref(false)

let alive = true
let observer: ResizeObserver | null = null
let grab: { x: number; y: number; from: Size } | null = null

const title = computed(() => {
  const subject = props.draft.subject.trim()
  return subject === '' ? 'Mensaje nuevo' : subject
})
const tooMany = computed(() => tooManyRecipients(props.draft.to))
const alertText = computed(() => props.draft.problem?.message ?? '')
const full = computed(() => presentation.value === 'full')
const mini = computed(() => presentation.value === 'mini')
const expanded = computed(() => presentation.value === 'max')

const state = computed(() => ({
  'compose-float': presentation.value === 'float',
  'compose-max': presentation.value === 'max',
  'compose-mini': presentation.value === 'mini',
  'compose-full': presentation.value === 'full',
  'compose-narrow': narrow.value,
  'compose-dragging': dragging.value,
  'compose-busy': sending.value,
}))

/** La CSP prohíbe `style=""`; el tamaño va por CSSOM. */
watch(
  [size, root],
  () => {
    const element = root.value
    if (element === null) return
    element.style.setProperty('--w', `${size.value.width}px`)
    element.style.setProperty('--h', `${size.value.height}px`)
  },
  { immediate: true },
)

function measure(): void {
  const parent = root.value?.parentElement ?? null
  if (parent === null) return
  const rect = parent.getBoundingClientRect()
  if (rect.width <= 0 || rect.height <= 0) return
  host.value = { width: rect.width, height: rect.height }
  rail.value = parsePx(getComputedStyle(parent).getPropertyValue('--rail'))
}

/** Último campo usado: al volver de minimizado o de otra vista se sigue donde se estaba. */
let last: HTMLElement | null = null
let scroll = 0

function rememberField(event: FocusEvent): void {
  const target = event.target
  if (target instanceof HTMLInputElement || target instanceof HTMLTextAreaElement) last = target
}

function resume(): void {
  if (last === null) {
    focusStart()
    return
  }
  last.focus()
  if (textArea.value !== null) textArea.value.scrollTop = scroll
}

function focusStart(): void {
  if (props.draft.to.trim() === '') {
    toInput.value?.focus()
    return
  }
  const area = textArea.value
  if (area === null) return
  area.focus()
  area.setSelectionRange(0, 0)
  area.scrollTop = 0
}

function setField(field: 'to' | 'subject' | 'text', event: Event): void {
  const target = event.target as HTMLInputElement | HTMLTextAreaElement
  props.draft[field] = target.value
}

function minimize(): void {
  if (presentation.value !== 'float' && presentation.value !== 'max') return
  beforeMini.value = presentation.value
  scroll = textArea.value?.scrollTop ?? 0
  presentation.value = 'mini'
  void nextTick(() => strip.value?.focus())
}

function restore(): void {
  if (presentation.value !== 'mini') return
  presentation.value = beforeMini.value
  void nextTick(resume)
}

function toggleExpand(): void {
  if (full.value || mini.value) return
  presentation.value = expanded.value ? 'float' : 'max'
}

function toggleFull(): void {
  if (full.value) {
    leaveFull()
    return
  }
  const hidden = mini.value
  beforeFull.value = presentation.value
  presentation.value = 'full'
  if (hidden) void nextTick(resume)
}

function leaveFull(): void {
  if (!full.value) return
  presentation.value = beforeFull.value
  if (mini.value) void nextTick(() => strip.value?.focus())
}

function close(): void {
  emit('close')
}

function askDiscard(): void {
  if (sending.value) return
  if (isEmpty(props.draft)) {
    emit('discard')
    return
  }
  asking.value = 'discard'
}

function acceptAsking(): void {
  const current = asking.value
  asking.value = null
  if (current === 'discard') {
    if (!sending.value) emit('discard')
    return
  }
  send(true)
}

function cancelAsking(): void {
  asking.value = null
  resume()
}

function warn(message: string): void {
  props.draft.problem = { message, signIn: false }
}

watch(
  () => props.draft.problem,
  () => void nextTick(() => alertBox.value?.scrollIntoView({ block: 'nearest' })),
)

/* Al enviar, el botón pulsado se desactiva y perdería el teclado. */
watch(sending, () => {
  if (!mini.value && root.value?.contains(document.activeElement)) panel.value?.focus()
})

watch(asking, (value) => {
  if (value !== null) void nextTick(() => confirmBox.value?.focus())
})

function send(confirmedSubject: boolean): void {
  if (sending.value || picking.value) return
  asking.value = null
  props.draft.problem = null
  const check = checkSend(props.draft, confirmedSubject)
  if (check.kind === 'error') {
    warn(check.message)
    return
  }
  if (check.kind === 'confirm-subject') {
    asking.value = 'subject'
    return
  }
  emit('send', {
    to: check.to,
    subject: check.subject,
    text: props.draft.text,
    files: props.draft.files.map((file) => file.token),
    inReplyTo: props.draft.inReplyTo,
  })
}

function release(tokens: string[]): void {
  if (tokens.length > 0) void props.api.dropFiles(tokens).catch(() => {})
}

async function attach(): Promise<void> {
  if (sending.value || picking.value) return
  picking.value = true
  props.draft.problem = null
  try {
    const added = await props.api.pickFiles(props.draft.files.map((file) => file.token))
    if (alive) props.draft.files.push(...added)
    else release(added.map((file) => file.token))
  } catch (failure) {
    if (alive) props.draft.problem = problemOf(failure)
  } finally {
    picking.value = false
  }
}

function detach(token: string): void {
  if (sending.value) return
  props.draft.files = props.draft.files.filter((file) => file.token !== token)
  release([token])
  panel.value?.focus()
}

/* Redimensionado: tirador arriba a la izquierda ---------------------------------- */

function onGripDown(event: PointerEvent): void {
  if (event.button !== 0 || presentation.value !== 'float') return
  const element = grip.value
  if (element === null) return
  event.preventDefault()
  element.focus()
  try {
    element.setPointerCapture(event.pointerId)
  } catch {
    // Sin captura el arrastre sigue mientras el puntero no salga del tirador.
  }
  window.addEventListener('pointerup', onGripUp)
  window.addEventListener('pointercancel', onGripUp)
  grab = { x: event.clientX, y: event.clientY, from: preferred.value }
  dragging.value = true
}

function onGripMove(event: PointerEvent): void {
  const started = grab
  if (started === null) return
  preferred.value = resize(
    started.from,
    event.clientX - started.x,
    event.clientY - started.y,
    space.value,
  )
}

function onGripUp(event: PointerEvent): void {
  if (grab === null) return
  grab = null
  dragging.value = false
  window.removeEventListener('pointerup', onGripUp)
  window.removeEventListener('pointercancel', onGripUp)
  const element = grip.value
  if (element !== null && element.hasPointerCapture(event.pointerId)) {
    element.releasePointerCapture(event.pointerId)
  }
}

function resetSize(): void {
  preferred.value = { ...DEFAULT_SIZE }
}

function onGripKey(event: KeyboardEvent): void {
  if (event.isComposing) return
  if (event.key === 'Home') {
    event.preventDefault()
    event.stopPropagation()
    resetSize()
    return
  }
  const delta = arrowDelta(event.key, event.shiftKey)
  if (delta === null) return
  event.preventDefault()
  event.stopPropagation()
  preferred.value = resize(preferred.value, delta.dx, delta.dy, space.value)
}

/* Teclado dentro del redactor ------------------------------------------------------ */

function focusables(): HTMLElement[] {
  const box = panel.value
  if (box === null) return []
  const nodes = box.querySelectorAll<HTMLElement>(
    'button:not([disabled]), input:not([disabled]), textarea:not([disabled])',
  )
  return [...nodes].filter((node) => node.offsetParent !== null)
}

function trapTab(event: KeyboardEvent): void {
  const items = focusables()
  const first = items[0]
  const last = items[items.length - 1]
  if (first === undefined || last === undefined) {
    event.preventDefault()
    return
  }
  const active = document.activeElement
  const index = items.findIndex((item) => item === active)
  if (event.shiftKey) {
    if (index <= 0) {
      event.preventDefault()
      last.focus()
    }
    return
  }
  if (index === -1 || index === items.length - 1) {
    event.preventDefault()
    first.focus()
  }
}

function onKeydown(event: KeyboardEvent): void {
  if (event.isComposing) return
  if (event.key === 'Enter' && (event.ctrlKey || event.metaKey)) {
    event.preventDefault()
    event.stopPropagation()
    if (!event.repeat) send(asking.value === 'subject')
    return
  }
  if (event.key === 'F11') {
    event.preventDefault()
    event.stopPropagation()
    toggleFull()
    return
  }
  if (event.key === 'Escape') {
    if (asking.value !== null) {
      event.preventDefault()
      event.stopPropagation()
      cancelAsking()
      return
    }
    if (full.value) {
      event.preventDefault()
      event.stopPropagation()
      leaveFull()
      return
    }
    event.preventDefault()
    event.stopPropagation()
    close()
    return
  }
  if (event.key === 'Tab' && full.value) trapTab(event)
}

onMounted(() => {
  measure()
  const parent = root.value?.parentElement ?? null
  if (parent !== null && typeof ResizeObserver !== 'undefined') {
    observer = new ResizeObserver(measure)
    observer.observe(parent)
  }
  window.addEventListener('resize', measure)
  void nextTick(focusStart)
})

onBeforeUnmount(() => {
  alive = false
  observer?.disconnect()
  observer = null
  window.removeEventListener('resize', measure)
  window.removeEventListener('pointerup', onGripUp)
  window.removeEventListener('pointercancel', onGripUp)
})
</script>

<template>
  <div ref="root" class="compose" :class="state" @keydown="onKeydown" @focusin="rememberField">
    <!-- Pulsar el velo no debe quitar el foco: Esc y F11 dejarían de responder. -->
    <div class="compose-shade" aria-hidden="true" @mousedown.prevent />
    <section
      ref="panel"
      class="compose-panel"
      tabindex="-1"
      :role="full ? 'dialog' : 'region'"
      :aria-modal="full ? 'true' : undefined"
      :aria-labelledby="titleId"
    >
      <header class="compose-head">
        <div class="compose-head-bar">
          <button
            ref="grip"
            class="compose-tool compose-grip"
            type="button"
            aria-label="Redimensionar el redactor"
            title="Arrastra o usa las flechas; Inicio recupera el tamaño"
            @pointerdown="onGripDown"
            @pointermove="onGripMove"
            @pointerup="onGripUp"
            @pointercancel="onGripUp"
            @lostpointercapture="onGripUp"
            @dblclick="resetSize"
            @keydown="onGripKey"
          >
            <svg class="compose-icon" viewBox="0 0 16 16" aria-hidden="true" focusable="false">
              <path d="M3.5 7.5 7.5 3.5M7.5 3.5H4M7.5 3.5V7M12.5 8.5 8.5 12.5M8.5 12.5H12M8.5 12.5V9" />
            </svg>
          </button>
          <h2 :id="titleId" class="compose-title">{{ title }}</h2>
          <div class="compose-tools">
            <button
              class="compose-tool compose-mini-btn"
              type="button"
              aria-label="Minimizar"
              title="Minimizar"
              @click="minimize"
            >
              <svg class="compose-icon" viewBox="0 0 16 16" aria-hidden="true" focusable="false">
                <path d="M3.5 8h9" />
              </svg>
            </button>
            <button
              class="compose-tool compose-expand"
              type="button"
              :aria-label="expanded ? 'Restaurar' : 'Ampliar'"
              :title="expanded ? 'Restaurar' : 'Ampliar'"
              @click="toggleExpand"
            >
              <svg class="compose-icon" viewBox="0 0 16 16" aria-hidden="true" focusable="false">
                <path
                  v-if="expanded"
                  d="M6.5 3v3.5H3M9.5 13v-3.5H13M3.5 3.5l3 3M12.5 12.5l-3-3"
                />
                <path v-else d="M3 6.5V3h3.5M13 9.5V13H9.5M3.5 3.5l4 4M12.5 12.5l-4-4" />
              </svg>
            </button>
            <button
              class="compose-tool compose-fullscreen"
              type="button"
              :aria-label="full ? 'Salir de pantalla completa' : 'Pantalla completa'"
              :title="full ? 'Salir de pantalla completa' : 'Pantalla completa'"
              @click="toggleFull"
            >
              <svg class="compose-icon" viewBox="0 0 16 16" aria-hidden="true" focusable="false">
                <path v-if="full" d="M2.5 6H6V2.5M10 2.5V6h3.5M13.5 10H10v3.5M6 13.5V10H2.5" />
                <path v-else d="M2.5 6V2.5H6M10 2.5h3.5V6M13.5 10v3.5H10M6 13.5H2.5V10" />
              </svg>
            </button>
            <button
              class="compose-tool compose-close"
              type="button"
              aria-label="Cerrar"
              title="Cerrar"
              @click="close"
            >
              <svg class="compose-icon" viewBox="0 0 16 16" aria-hidden="true" focusable="false">
                <path d="M4 4l8 8M12 4l-8 8" />
              </svg>
            </button>
          </div>
        </div>
        <button ref="strip" class="compose-strip" type="button" title="Restaurar" @click="restore">
          <span class="compose-strip-title">{{ title }}</span>
          <span v-if="sending" class="compose-strip-note">{{ SENDING }}</span>
          <span v-else-if="alertText !== ''" class="compose-strip-note compose-strip-bad">
            <svg class="compose-icon" viewBox="0 0 16 16" aria-hidden="true" focusable="false">
              <path d="M8 2.5 14 13H2L8 2.5Z" />
              <path d="M8 6.5v3M8 11.3h.01" />
            </svg>
            <span>Error al enviar</span>
          </span>
        </button>
      </header>

      <div class="compose-scroll">
        <div v-if="alertText !== ''" ref="alertBox" class="alert compose-alert" role="alert">
          <svg class="compose-icon" viewBox="0 0 16 16" aria-hidden="true" focusable="false">
            <path d="M8 2.5 14 13H2L8 2.5Z" />
            <path d="M8 6.5v3M8 11.3h.01" />
          </svg>
          <p class="compose-alert-text">{{ alertText }}</p>
          <button v-if="draft.problem?.signIn" class="btn btn-quiet" type="button" @click="emit('enter')">
            Volver a entrar
          </button>
        </div>

        <div class="compose-rows">
          <div class="compose-row">
            <span class="compose-label">De</span>
            <span class="compose-value compose-from">{{ draft.from }}</span>
          </div>
          <div class="compose-row">
            <label class="compose-label" :for="toId">Para</label>
            <input
              :id="toId"
              ref="toInput"
              class="compose-input"
              type="text"
              inputmode="email"
              placeholder="nombre@ejemplo.com"
              autocomplete="off"
              autocapitalize="off"
              autocorrect="off"
              spellcheck="false"
              :value="draft.to"
              :readonly="sending"
              :aria-invalid="tooMany ? 'true' : undefined"
              :aria-describedby="tooMany ? toNoteId : undefined"
              @input="setField('to', $event)"
            />
          </div>
          <p v-if="tooMany" :id="toNoteId" class="compose-note">{{ TO_MANY }}</p>
          <div class="compose-row">
            <label class="compose-label" :for="subjectId">Asunto</label>
            <input
              :id="subjectId"
              class="compose-input"
              type="text"
              placeholder="Sin asunto"
              autocomplete="off"
              :value="draft.subject"
              :readonly="sending"
              @input="setField('subject', $event)"
            />
          </div>
        </div>

        <textarea
          ref="textArea"
          class="compose-text"
          aria-label="Mensaje"
          placeholder="Escribe el mensaje…"
          spellcheck="true"
          :value="draft.text"
          :readonly="sending"
          @input="setField('text', $event)"
        />

        <ul v-if="draft.files.length > 0" class="compose-files">
          <li v-for="file in draft.files" :key="file.token" class="compose-file">
            <svg class="compose-icon" viewBox="0 0 16 16" aria-hidden="true" focusable="false">
              <path
                d="M12.5 7.5 7 13a3 3 0 0 1-4.2-4.2L9 2.6a2 2 0 0 1 2.9 2.9L6 11.4a1 1 0 0 1-1.4-1.4L9.9 5"
              />
            </svg>
            <span class="compose-file-name">{{ file.name }}</span>
            <span class="compose-file-size">{{ formatSize(file.size) }}</span>
            <button
              class="compose-tool compose-file-drop"
              type="button"
              :disabled="sending"
              :aria-label="`Quitar ${file.name}`"
              :title="`Quitar ${file.name}`"
              @click="detach(file.token)"
            >
              <svg class="compose-icon" viewBox="0 0 16 16" aria-hidden="true" focusable="false">
                <path d="M5 5l6 6M11 5l-6 6" />
              </svg>
            </button>
          </li>
        </ul>
      </div>

      <div
        v-if="asking !== null"
        ref="confirmBox"
        class="compose-confirm"
        role="group"
        tabindex="-1"
        :aria-labelledby="askId"
      >
        <p :id="askId" class="compose-confirm-text">
          {{ asking === 'discard' ? 'Se perderá este mensaje.' : 'El asunto está vacío.' }}
        </p>
        <div class="compose-confirm-actions">
          <button class="btn btn-quiet" type="button" @click="cancelAsking">Cancelar</button>
          <button class="btn compose-confirm-go" type="button" @click="acceptAsking">
            {{ asking === 'discard' ? 'Descartar' : 'Enviar sin asunto' }}
          </button>
        </div>
      </div>

      <footer class="compose-foot">
        <button
          class="btn btn-primary compose-send"
          type="button"
          :disabled="sending || picking"
          @click="send(false)"
        >
          {{ sending ? SENDING : 'Enviar' }}
        </button>
        <button class="btn btn-quiet" type="button" :disabled="sending || picking" @click="attach">
          Adjuntar
        </button>
        <button
          class="btn btn-quiet compose-discard"
          type="button"
          :disabled="sending"
          @click="askDiscard"
        >
          Descartar
        </button>
      </footer>
    </section>
  </div>
</template>
