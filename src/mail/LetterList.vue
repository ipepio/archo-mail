<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import type { Letter } from '../api.ts'
import {
  avatarTone,
  correspondent,
  formatCount,
  formatDate,
  initials,
  isoDate,
  shownName,
} from './mailbox.ts'
import MailIcon from './Icon.vue'

const props = defineProps<{
  title: string
  /** Dirección de la cuenta: en lo enviado se muestra a quién. */
  own: string
  letters: Letter[]
  selectedId: string | null
  query: string
  loading: boolean
  refreshing: boolean
  loaded: boolean
  /** El servidor sigue buscando; mientras, se ven los resultados ya cargados. */
  searching: boolean
  /** Mensajes de la carpeta completa; null si no procede. */
  total: number | null
  more: boolean
  loadingMore: boolean
  moreError: string
  error: string
  emptyMessage: string
}>()

const emit = defineEmits<{
  select: [id: string]
  refresh: []
  retry: []
  search: []
  more: []
  'update:query': [value: string]
}>()

const searchInput = ref<HTMLInputElement | null>(null)
const scroller = ref<HTMLElement | null>(null)
const rowsEl = ref<HTMLUListElement | null>(null)

const rows = computed(() =>
  props.letters.map((letter) => {
    const other = correspondent(letter, props.own)
    const name = shownName(other)
    return {
      letter,
      initials: initials(other.name, other.address),
      tone: avatarTone(other.address || other.name),
      date: formatDate(letter.date),
      subject: letter.subject.trim() === '' ? '(Sin asunto)' : letter.subject,
      name,
      title: other.name.trim() === '' ? name : `${name}\n${other.address}`,
    }
  }),
)

const status = computed(() => {
  if (props.searching) return 'Buscando…'
  return props.refreshing ? 'Actualizando…' : ''
})

/** Distancia al final, en píxeles, a la que se piden más mensajes. */
const AHEAD = 900

/** Sin altura la lista está oculta: no se pide nada que nadie ve. */
function checkEnd(): void {
  const el = scroller.value
  if (el === null || el.clientHeight === 0) return
  if (!props.more || props.loadingMore || props.refreshing) return
  // Tras un fallo se espera a que alguien reintente.
  if (props.error !== '' || props.moreError !== '') return
  if (el.scrollHeight - el.scrollTop - el.clientHeight < AHEAD) emit('more')
}

let resize: ResizeObserver | null = null
onMounted(() => {
  if (scroller.value === null) return
  resize = new ResizeObserver(checkEnd)
  resize.observe(scroller.value)
})
onBeforeUnmount(() => resize?.disconnect())

// Tras cada página: si aún no llena la vista, se pide la siguiente.
watch(
  () => [props.letters.length, props.more, props.loadingMore, props.refreshing, props.error],
  () => checkEnd(),
  { flush: 'post' },
)
watch(
  () => props.title,
  () => scroller.value?.scrollTo({ top: 0 }),
  { flush: 'post' },
)

function rowButtons(): HTMLButtonElement[] {
  if (rowsEl.value === null) return []
  return Array.from(rowsEl.value.querySelectorAll<HTMLButtonElement>('.mail-row'))
}

function scrollToSelected(focus: boolean): void {
  const index = props.letters.findIndex((letter) => letter.id === props.selectedId)
  if (index < 0) return
  const button = rowButtons()[index]
  if (button === undefined) return
  button.scrollIntoView({ block: 'nearest' })
  if (focus) button.focus()
}

function focusSelected(): void {
  void nextTick(() => scrollToSelected(true))
}

function focusSearch(): void {
  searchInput.value?.focus()
  searchInput.value?.select()
}

function onInput(event: Event): void {
  const target = event.target
  if (target instanceof HTMLInputElement) emit('update:query', target.value)
}

function clearSearch(): void {
  emit('update:query', '')
  void nextTick(focusSearch)
}

watch(
  () => props.selectedId,
  () => {
    void nextTick(() => scrollToSelected(false))
  },
)

defineExpose({ focusSelected, focusSearch })
</script>

<template>
  <section class="mail-list" aria-labelledby="mail-list-title">
    <header class="mail-list-head">
      <div class="mail-list-title-row">
        <h2 id="mail-list-title" class="mail-list-title" :title="props.title">{{ props.title }}</h2>
        <span class="mail-list-status" role="status">{{ status }}</span>
        <span v-if="status === '' && props.total !== null" class="mail-list-status">
          {{ formatCount(props.total) }}
          <span class="sr-only">{{ props.total === 1 ? 'mensaje' : 'mensajes' }}</span>
        </span>
        <button
          class="mail-icon-button"
          type="button"
          aria-label="Actualizar"
          title="Actualizar"
          :disabled="props.loading || props.refreshing"
          @click="emit('refresh')"
        >
          <MailIcon name="refresh" />
        </button>
      </div>

      <div class="mail-search">
        <span class="mail-search-icon" aria-hidden="true"><MailIcon name="search" /></span>
        <input
          id="mail-search"
          ref="searchInput"
          class="input mail-search-input"
          type="search"
          :value="props.query"
          placeholder="Buscar en toda la carpeta"
          aria-label="Buscar en toda la carpeta"
          autocomplete="off"
          spellcheck="false"
          @input="onInput"
          @keydown.enter.prevent="emit('search')"
        />
        <button
          v-if="props.query !== ''"
          class="mail-search-clear"
          type="button"
          aria-label="Limpiar búsqueda"
          title="Limpiar búsqueda"
          @click="clearSearch"
        >
          <MailIcon name="close" />
        </button>
      </div>
    </header>

    <div v-if="props.error !== ''" class="mail-banner" role="status">
      <p class="alert">{{ props.error }}</p>
      <button class="btn btn-quiet" type="button" @click="emit('retry')">Reintentar</button>
    </div>

    <div ref="scroller" class="mail-list-scroll" @scroll.passive="checkEnd">
      <p v-if="props.loading && !props.loaded" class="mail-status" role="status">
        Cargando mensajes…
      </p>
      <p
        v-else-if="props.loaded && props.letters.length === 0 && !props.searching && !props.more && props.error === ''"
        class="mail-empty"
      >
        {{ props.emptyMessage }}
      </p>
      <ul v-else-if="props.letters.length > 0" ref="rowsEl" class="mail-rows">
        <li v-for="row in rows" :key="row.letter.id">
          <button
            class="mail-row"
            :class="{ 'mail-row-unread': row.letter.unread }"
            type="button"
            :aria-current="row.letter.id === props.selectedId ? 'true' : undefined"
            @click="emit('select', row.letter.id)"
          >
            <span class="mail-avatar" :class="`mail-avatar-${row.tone}`" aria-hidden="true">
              {{ row.initials }}
            </span>
            <span class="mail-row-main">
              <span class="mail-row-top">
                <span class="mail-row-name" :title="row.title">{{ row.name }}</span>
                <time class="mail-row-date" :datetime="isoDate(row.letter.date)">{{ row.date }}</time>
              </span>
              <span class="mail-row-subject">
                <span v-if="row.letter.unread" class="mail-dot" aria-hidden="true"></span>
                <span class="mail-row-subject-text" :title="row.subject">{{ row.subject }}</span>
                <span v-if="row.letter.starred" class="mail-star" title="Destacado">
                  <MailIcon name="star" />
                  <span class="sr-only">Destacado</span>
                </span>
              </span>
              <span class="mail-row-preview">{{ row.letter.preview }}</span>
              <span v-if="row.letter.unread" class="sr-only">Sin leer</span>
            </span>
          </button>
        </li>
      </ul>

      <div v-if="props.moreError !== ''" class="mail-more" role="status">
        <p class="alert">{{ props.moreError }}</p>
        <button class="btn btn-quiet" type="button" @click="emit('more')">Reintentar</button>
      </div>
      <p v-else-if="props.loadingMore" class="mail-status mail-more-status" role="status">
        Cargando más mensajes…
      </p>
      <div v-else-if="props.more" class="mail-more">
        <button class="btn btn-quiet" type="button" @click="emit('more')">Cargar más</button>
      </div>
    </div>
  </section>
</template>
