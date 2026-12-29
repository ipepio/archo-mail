<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, ref } from 'vue'
import type { Saved } from '../api.ts'
import { FOLDERS, avatarTone, initials, type Folder, type FolderDef } from './mailbox.ts'
import MailIcon from './Icon.vue'

const props = defineProps<{
  account: Saved
  accounts: Saved[]
  folder: Folder
  unread: number
  drafts: number
  /** Otras carpetas del servidor. */
  extras: FolderDef[]
  extrasError: string
}>()

const emit = defineEmits<{
  compose: []
  select: [email: string]
  folder: [folder: Folder]
  reload: []
  add: []
  manage: []
}>()

const menuOpen = ref(false)
const root = ref<HTMLElement | null>(null)
const trigger = ref<HTMLButtonElement | null>(null)
const menu = ref<HTMLElement | null>(null)

const accountInitials = computed(() => initials('', props.account.email))
const accountTone = computed(() => avatarTone(props.account.email))

function stateLabel(account: Saved): string {
  return account.state === 'ready' ? 'Conectada' : 'Hay que volver a entrar'
}

function countFor(folder: Folder): number {
  if (folder === 'inbox') return props.unread
  if (folder === 'drafts') return props.drafts
  return 0
}

function folderLabel(item: FolderDef): string {
  const count = countFor(item.key)
  if (item.key === 'inbox' && count > 0) return `${item.title}, ${count} sin leer`
  if (item.key === 'drafts' && count > 0) {
    return `${item.title}, ${count} ${count === 1 ? 'borrador' : 'borradores'}`
  }
  return item.title
}

function leaf(title: string): string {
  return title.split(' / ').at(-1) ?? title
}

async function toggleMenu(): Promise<void> {
  menuOpen.value = !menuOpen.value
  if (!menuOpen.value) return
  await nextTick()
  menu.value?.querySelector<HTMLButtonElement>('button')?.focus()
}

function closeMenu(): void {
  menuOpen.value = false
  void nextTick(() => trigger.value?.focus())
}

function choose(email: string): void {
  closeMenu()
  emit('select', email)
}

function act(action: 'add' | 'manage'): void {
  menuOpen.value = false
  if (action === 'add') emit('add')
  else emit('manage')
}

/** Las flechas recorren el menú; sin esto moverían la lista de mensajes. */
function onMenuKey(event: KeyboardEvent): void {
  const items = [...(menu.value?.querySelectorAll<HTMLButtonElement>('button') ?? [])]
  const index = items.findIndex((item) => item === document.activeElement)
  const next = {
    ArrowDown: (index + 1) % items.length,
    ArrowUp: (index - 1 + items.length) % items.length,
    Home: 0,
    End: items.length - 1,
  }[event.key]
  if (next === undefined) return
  event.preventDefault()
  event.stopPropagation()
  items[next]?.focus()
}

function onDocPointer(event: PointerEvent): void {
  if (!menuOpen.value) return
  const target = event.target
  if (root.value !== null && target instanceof Node && root.value.contains(target)) return
  menuOpen.value = false
}

function onWindowKey(event: KeyboardEvent): void {
  if (!menuOpen.value || event.key !== 'Escape') return
  event.preventDefault()
  event.stopPropagation()
  closeMenu()
}

onMounted(() => {
  document.addEventListener('pointerdown', onDocPointer)
  window.addEventListener('keydown', onWindowKey, true)
})

onBeforeUnmount(() => {
  document.removeEventListener('pointerdown', onDocPointer)
  window.removeEventListener('keydown', onWindowKey, true)
})
</script>

<template>
  <aside ref="root" class="mail-rail" aria-label="Correo">
    <div class="mail-rail-top">
      <button
        class="btn btn-primary mail-compose"
        type="button"
        aria-label="Redactar"
        title="Redactar"
        @click="emit('compose')"
      >
        <MailIcon name="compose" />
        <span class="mail-rail-label">Redactar</span>
      </button>

      <div class="mail-account">
        <button
          ref="trigger"
          class="mail-account-button"
          type="button"
          aria-haspopup="menu"
          :aria-expanded="menuOpen"
          :aria-label="`Cuenta ${account.email}, ${stateLabel(account)}. Cambiar de cuenta`"
          :title="`${account.email} · ${stateLabel(account)}`"
          @click="toggleMenu"
        >
          <span class="mail-avatar mail-avatar-small" :class="`mail-avatar-${accountTone}`" aria-hidden="true">
            {{ accountInitials }}
          </span>
          <span class="mail-account-text mail-rail-label">
            <span class="mail-account-email">{{ account.email }}</span>
            <span
              class="mail-account-state"
              :class="account.state === 'ready' ? 'mail-state-ok' : 'mail-state-warn'"
            >
              {{ stateLabel(account) }}
            </span>
          </span>
          <span class="mail-account-chevron mail-rail-label" aria-hidden="true">
            <MailIcon name="chevron" />
          </span>
        </button>

        <div v-if="menuOpen" ref="menu" class="mail-menu" role="menu" aria-label="Cuentas" @keydown="onMenuKey">
          <button
            v-for="item in accounts"
            :key="item.email"
            class="mail-menu-item mail-menu-account"
            type="button"
            role="menuitemradio"
            :aria-checked="item.email === account.email ? 'true' : 'false'"
            @click="choose(item.email)"
          >
            <span class="mail-menu-email">{{ item.email }}</span>
            <span
              class="mail-menu-state"
              :class="item.state === 'ready' ? 'mail-state-ok' : 'mail-state-warn'"
            >
              {{ stateLabel(item) }}
            </span>
          </button>
          <div class="mail-menu-sep" role="separator"></div>
          <button class="mail-menu-item" type="button" role="menuitem" @click="act('add')">
            Añadir cuenta
          </button>
          <button class="mail-menu-item" type="button" role="menuitem" @click="act('manage')">
            Gestionar cuentas
          </button>
        </div>
      </div>
    </div>

    <nav class="mail-folders" aria-label="Carpetas">
      <button
        v-for="item in FOLDERS"
        :key="item.key"
        class="mail-folder"
        :class="{ 'mail-folder-current': folder === item.key }"
        type="button"
        :aria-current="folder === item.key ? 'page' : undefined"
        :aria-label="folderLabel(item)"
        :title="folderLabel(item)"
        @click="emit('folder', item.key)"
      >
        <MailIcon :name="item.icon" />
        <span class="mail-rail-label mail-folder-title">{{ item.title }}</span>
        <span v-if="countFor(item.key) > 0" class="mail-count" aria-hidden="true">
          {{ countFor(item.key) }}
        </span>
      </button>

      <template v-if="extras.length > 0 || extrasError !== ''">
        <h2 id="mail-extra-title" class="mail-folders-title mail-rail-label">Más carpetas</h2>
        <div class="mail-folders-sep" aria-hidden="true"></div>
      </template>
      <button
        v-for="item in extras"
        :key="item.key"
        class="mail-folder"
        :class="{ 'mail-folder-current': folder === item.key }"
        type="button"
        :aria-current="folder === item.key ? 'page' : undefined"
        :aria-label="item.title"
        :title="item.title"
        @click="emit('folder', item.key)"
      >
        <MailIcon :name="item.icon" />
        <span class="mail-rail-label mail-folder-title">{{ item.title }}</span>
        <!-- En la barra estrecha todas las carpetas propias tendrían el mismo icono. -->
        <span v-if="item.icon === 'folder'" class="mail-folder-initials" aria-hidden="true">
          {{ initials(leaf(item.title)) }}
        </span>
      </button>
      <div v-if="extrasError !== ''" class="mail-folders-error" role="status">
        <span class="mail-rail-label">No se pudieron cargar las carpetas.</span>
        <button
          class="btn btn-quiet"
          type="button"
          aria-label="Volver a cargar las carpetas"
          :title="extrasError"
          @click="emit('reload')"
        >
          <MailIcon name="refresh" />
          <span class="mail-rail-label">Reintentar</span>
        </button>
      </div>
    </nav>
  </aside>
</template>
