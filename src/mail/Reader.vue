<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import type { Body, Letter } from '../api.ts'
import { currentLook, frameUrl } from './frame.ts'
import { useMedia } from './media.ts'
import { allowedImages, alwaysImages } from './images.ts'
import {
  avatarTone,
  correspondent,
  formatFullDate,
  formatShortDate,
  formatSize,
  initials,
  isoDate,
  linkify,
  shownName,
  type TextSegment,
} from './mailbox.ts'
import MailIcon from './Icon.vue'

const props = defineProps<{
  letter: Letter | null
  body: Body | null
  /** Dirección de la cuenta: en lo enviado se muestra a quién. */
  own: string
  /** Enviado en esta sesión: solo lectura. */
  local: boolean
  loading: boolean
  error: string
}>()

const emit = defineEmits<{
  back: []
  reply: []
  forward: []
  star: []
  unread: []
  retry: []
  save: [token: string]
  'open-link': [url: string]
}>()

const scroller = ref<HTMLElement | null>(null)

const subjectText = computed(() => {
  if (props.letter === null) return ''
  return props.letter.subject.trim() === '' ? '(Sin asunto)' : props.letter.subject
})

const person = computed(() =>
  props.letter === null
    ? { name: '', address: '', outgoing: false }
    : correspondent(props.letter, props.own),
)

const displayName = computed(() => shownName(person.value))

/** Sin nombre, la dirección ya es el título: no se repite debajo. */
const secondLine = computed(() => (person.value.name.trim() === '' ? '' : person.value.address))

const avatarInitials = computed(() => initials(person.value.name, person.value.address))
const avatarToneOf = computed(() => avatarTone(person.value.address || person.value.name))

const shortDate = computed(() => (props.letter === null ? '' : formatShortDate(props.letter.date)))
const fullDate = computed(() => (props.letter === null ? '' : formatFullDate(props.letter.date)))
const dateTime = computed(() => (props.letter === null ? '' : isoDate(props.letter.date)))

const segments = computed<TextSegment[]>(() => {
  if (props.body === null) return []
  return linkify(props.body.text)
})

/** Los mismos cortes que las hojas de estilo: oscuro salvo que el sistema pida claro. */
const light = useMedia('(prefers-color-scheme: light)')
const narrow = useMedia('(max-width: 619px)')

const frame = computed(() => props.body?.html ?? null)

const showImages = computed(
  () => alwaysImages.value || (props.letter !== null && allowedImages.has(props.letter.id)),
)

const imagesHidden = computed(() => frame.value?.remote === true && !showImages.value)

const frameSource = computed(() =>
  frame.value === null
    ? ''
    : frameUrl(frame.value.url, frame.value.remote && showImages.value, currentLook(!light.value, narrow.value)),
)

/** Las imágenes que ya se ven dentro del mensaje no se repiten como adjuntos. */
const attachments = computed(() => {
  const embedded = new Set(frame.value?.embedded)
  return (props.body?.files ?? []).filter((file) => !embedded.has(file.token))
})

function allowImages(always: boolean): void {
  if (always) alwaysImages.value = true
  else if (props.letter !== null) allowedImages.add(props.letter.id)
}

/** El foco va al mensaje: anuncia el asunto y conserva los atajos. Tab entra en el marco. */
function focusBody(): void {
  scroller.value?.focus()
}

watch(
  () => props.letter?.id,
  () => {
    if (scroller.value !== null) scroller.value.scrollTop = 0
  },
  { flush: 'post' },
)

defineExpose({ focusBody })
</script>

<template>
  <section
    class="mail-reader"
    :class="{ 'mail-reader-empty': letter === null }"
    aria-label="Lector del mensaje"
  >
    <p v-if="letter === null" class="mail-empty">Elige un mensaje de la lista para leerlo.</p>

    <template v-else>
      <header class="mail-reader-head">
        <div class="mail-reader-bar">
          <button class="btn btn-quiet mail-back" type="button" aria-label="Volver a la lista" @click="emit('back')">
            <MailIcon name="back" />
            <span>Volver</span>
          </button>
          <div v-if="!local" class="mail-reader-actions">
            <button class="btn btn-quiet" type="button" title="Responder" :disabled="body === null" @click="emit('reply')">
              <MailIcon name="reply" />
              <span>Responder</span>
            </button>
            <button class="btn btn-quiet" type="button" title="Reenviar" :disabled="body === null" @click="emit('forward')">
              <MailIcon name="forward" />
              <span>Reenviar</span>
            </button>
            <button
              class="btn btn-quiet mail-action-icon"
              type="button"
              title="Destacar"
              :aria-pressed="letter.starred"
              @click="emit('star')"
            >
              <MailIcon name="star" />
              <span>Destacar</span>
            </button>
            <button class="btn btn-quiet mail-action-icon" type="button" title="Marcar como no leído" @click="emit('unread')">
              <MailIcon name="mail" />
              <span>Marcar como no leído</span>
            </button>
          </div>
        </div>

        <h2 id="mail-reader-subject" class="mail-reader-subject">
          {{ subjectText }}
        </h2>

        <div class="mail-reader-from">
          <span class="mail-avatar mail-avatar-large" :class="`mail-avatar-${avatarToneOf}`" aria-hidden="true">
            {{ avatarInitials }}
          </span>
          <span class="mail-reader-person">
            <span class="mail-reader-name">{{ displayName }}</span>
            <span v-if="secondLine !== ''" class="mail-reader-address">{{ secondLine }}</span>
          </span>
          <time class="mail-reader-date" :datetime="dateTime" :title="fullDate">{{ shortDate }}</time>
        </div>
      </header>

      <!-- El mismo elemento con texto o con marco: al llegar el mensaje no se pierde el foco. -->
      <div
        ref="scroller"
        :class="frame === null ? 'mail-reader-scroll' : 'mail-reader-page'"
        role="article"
        tabindex="0"
        aria-labelledby="mail-reader-subject"
      >
        <template v-if="frame !== null">
          <div v-if="imagesHidden" class="mail-images">
            <p class="mail-images-text">
              Imágenes ocultas. Al mostrarlas, quien envía puede saber que lo has abierto.
            </p>
            <span class="mail-images-actions">
              <button class="btn btn-quiet" type="button" @click="allowImages(false)">Mostrar</button>
              <button class="btn btn-quiet" type="button" @click="allowImages(true)">
                Mostrar siempre
              </button>
            </span>
          </div>
          <!-- Sin `allow-*`: ni scripts, ni formularios, ni ventanas. Un marco nuevo por mensaje
               no deja historial al que volver. -->
          <iframe
            :key="frameSource"
            class="mail-frame"
            title="Contenido del mensaje"
            sandbox=""
            referrerpolicy="no-referrer"
            :src="frameSource"
          ></iframe>
        </template>

        <div v-else class="mail-reader-content">
          <template v-if="body === null">
            <p class="mail-preview">{{ letter.preview }}</p>
            <p v-if="loading && error === ''" class="mail-status" role="status">
              Cargando el mensaje…
            </p>
            <div v-else-if="error !== ''" class="mail-banner" role="status">
              <p class="alert">{{ error }}</p>
              <button class="btn btn-quiet" type="button" @click="emit('retry')">Reintentar</button>
            </div>
          </template>

          <div v-else class="mail-body">
            <template v-for="(segment, index) in segments" :key="index">
              <button
                v-if="segment.kind === 'link'"
                class="mail-body-link"
                type="button"
                @click="emit('open-link', segment.url)"
              >
                {{ segment.text }}
              </button>
              <span v-else class="mail-body-text">{{ segment.text }}</span>
            </template>
          </div>
        </div>
      </div>

      <section v-if="attachments.length > 0" class="mail-files" aria-labelledby="mail-files-title">
        <h3 id="mail-files-title" class="mail-files-title">Adjuntos</h3>
        <ul class="mail-file-list">
          <li v-for="file in attachments" :key="file.token" class="mail-file">
            <span class="mail-file-icon" aria-hidden="true"><MailIcon name="attach" /></span>
            <span class="mail-file-name">{{ file.name }}</span>
            <span class="mail-file-size">{{ formatSize(file.size) }}</span>
            <button
              v-if="!local"
              class="btn btn-quiet"
              type="button"
              :aria-label="`Guardar ${file.name}`"
              @click="emit('save', file.token)"
            >
              Guardar
            </button>
          </li>
        </ul>
      </section>
    </template>
  </section>
</template>
