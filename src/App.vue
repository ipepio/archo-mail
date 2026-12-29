<script setup lang="ts">
import { onMounted, ref, shallowRef } from 'vue'
import { tauri, type Api, type Saved } from './api.ts'
import AccountsFlow from './AccountsFlow.vue'
import MailScreen from './mail/MailScreen.vue'

const api = shallowRef<Api | null>(null)
const accounts = ref<Saved[]>([])
/** `null` muestra el correo; si no, por dónde se entra en la gestión de cuentas. */
const managing = ref<'accounts' | 'email' | Saved | null>(null)

async function loadApi(): Promise<Api> {
  if (import.meta.env.DEV) {
    const { selectApi } = await import('./demo.ts')
    return selectApi()
  }
  return tauri
}

/** Si la lista no se puede leer, la gestión de cuentas explica el motivo. */
async function show(client: Api): Promise<void> {
  try {
    accounts.value = await client.accounts()
    managing.value = accounts.value.length > 0 ? null : 'email'
  } catch {
    managing.value = 'accounts'
  }
}

onMounted(async () => {
  const client = await loadApi()
  await show(client)
  api.value = client
})
</script>

<template>
  <template v-if="api !== null">
    <!-- Se oculta sin desmontar: los borradores siguen vivos al gestionar cuentas. -->
    <MailScreen
      v-if="accounts.length > 0"
      v-show="managing === null"
      :api="api"
      :accounts="accounts"
      :active="managing === null"
      @manage="managing = 'accounts'"
      @add="managing = 'email'"
      @enter="managing = $event"
    />
    <AccountsFlow
      v-if="managing !== null"
      :api="api"
      :start="managing"
      :can-leave="accounts.length > 0"
      @leave="show(api)"
    />
  </template>
</template>
