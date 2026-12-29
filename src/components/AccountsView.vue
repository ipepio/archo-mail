<script setup lang="ts">
import { computed, nextTick, ref, watch } from 'vue'
import type { Saved } from '../api.ts'
import { accountState } from '../flow.ts'
import { alwaysImages } from '../mail/images.ts'

const props = defineProps<{
  accounts: Saved[] | null
  error: string
  busy: boolean
  confirming: string | null
  rowError: { email: string; text: string } | null
}>()

const emit = defineEmits<{
  retry: []
  add: []
  enter: [account: Saved]
  askRemove: [email: string]
  cancelRemove: []
  remove: [email: string]
}>()

const addButton = ref<HTMLButtonElement | null>(null)

const rows = computed(() =>
  (props.accounts ?? []).map((account) => ({
    account,
    email: account.email,
    provider: account.provider,
    state: accountState(account),
  })),
)

function cancelId(email: string): string {
  return `cancel-remove-${email}`
}

function removeId(email: string): string {
  return `remove-${email}`
}

watch(
  () => props.confirming,
  async (now, before) => {
    await nextTick()
    if (now !== null) {
      document.getElementById(cancelId(now))?.focus()
      return
    }
    if (before !== null) {
      const target = document.getElementById(removeId(before)) ?? addButton.value
      target?.focus()
    }
  },
)
</script>

<template>
  <div class="stack">
    <p v-if="props.accounts === null" class="status" role="status">Cargando cuentas…</p>

    <template v-else>
      <p v-if="rows.length === 0 && props.error === ''" class="empty">
        Todavía no hay cuentas guardadas en este equipo.
      </p>

      <ul v-if="rows.length > 0" class="account-list">
        <li v-for="row in rows" :key="row.email" class="account">
          <div class="account-main">
            <div class="account-id">
              <span class="account-email">{{ row.email }}</span>
              <span class="account-meta">
                <span class="state" :class="row.state.ok ? 'state-ok' : 'state-warn'">
                  <svg
                    v-if="row.state.ok"
                    viewBox="0 0 16 16"
                    width="14"
                    height="14"
                    aria-hidden="true"
                    focusable="false"
                  >
                    <path
                      fill="none"
                      stroke="currentColor"
                      stroke-width="2"
                      stroke-linecap="round"
                      stroke-linejoin="round"
                      d="M3.5 8.5l3 3 6-7"
                    />
                  </svg>
                  <svg
                    v-else
                    viewBox="0 0 16 16"
                    width="14"
                    height="14"
                    aria-hidden="true"
                    focusable="false"
                  >
                    <path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" d="M8 2.5v6" />
                    <circle cx="8" cy="12.5" r="1" fill="currentColor" />
                  </svg>
                  {{ row.state.label }}
                </span>
                <span class="meta-sep" aria-hidden="true">·</span>
                <span>{{ row.provider }}</span>
              </span>
            </div>

            <div v-if="props.confirming !== row.email" class="account-actions">
              <button
                v-if="!row.state.ok"
                :id="`enter-${row.email}`"
                class="btn btn-quiet"
                type="button"
                :disabled="props.busy"
                @click="emit('enter', row.account)"
              >
                Entrar
              </button>
              <button
                :id="removeId(row.email)"
                class="btn btn-quiet"
                type="button"
                :disabled="props.busy"
                @click="emit('askRemove', row.email)"
              >
                Quitar
              </button>
            </div>
          </div>

          <div v-if="props.confirming === row.email" class="confirm">
            <p class="confirm-text">
              ¿Quitar esta cuenta? Se olvidará la sesión de {{ row.email }} en este equipo.
            </p>
            <div class="account-actions">
              <button class="btn btn-danger" type="button" :disabled="props.busy" @click="emit('remove', row.email)">
                {{ props.busy ? 'Quitando…' : 'Quitar' }}
              </button>
              <button
                :id="cancelId(row.email)"
                class="btn btn-quiet"
                type="button"
                :disabled="props.busy"
                @click="emit('cancelRemove')"
              >
                Cancelar
              </button>
            </div>
          </div>

          <p
            v-if="props.rowError !== null && props.rowError.email === row.email"
            class="alert"
            role="alert"
          >
            {{ props.rowError.text }}
          </p>
        </li>
      </ul>

      <template v-if="props.error !== ''">
        <p class="alert" role="alert">{{ props.error }}</p>
        <button class="btn" type="button" @click="emit('retry')">Reintentar</button>
      </template>

      <button ref="addButton" class="btn btn-primary" type="button" @click="emit('add')">
        Añadir cuenta
      </button>

      <label v-if="rows.length > 0" class="option">
        <input v-model="alwaysImages" class="option-box" type="checkbox" />
        <span class="option-body">
          <span class="option-label">Mostrar siempre las imágenes de los mensajes</span>
          <span class="option-detail">Quien los envía puede saber cuándo los abres.</span>
        </span>
      </label>
    </template>
  </div>
</template>
