<script setup lang="ts">
import { ref, watch } from 'vue'
import type { AccessPlan } from '../flow.ts'
import PasswordField from './PasswordField.vue'

type Plan = Extract<AccessPlan, { kind: 'app_password' | 'bridge' | 'password' }>

const props = defineProps<{
  plan: Plan
  busy: boolean
  error: string
}>()

const emit = defineEmits<{
  connect: [secret: string]
  help: []
}>()

const secret = ref('')
const localError = ref('')

watch(secret, () => {
  localError.value = ''
})

function submit(): void {
  if (props.busy) return
  if (secret.value.trim() === '') {
    localError.value = 'Escribe la contraseña para continuar.'
    return
  }
  localError.value = ''
  emit('connect', secret.value)
}
</script>

<template>
  <div class="stack">
    <ol v-if="plan.kind === 'app_password'" class="steps">
      <li v-for="step in plan.steps" :key="step">{{ step }}</li>
    </ol>
    <p v-else class="lead">{{ plan.detail }}</p>

    <button
      v-if="plan.helpLabel !== null"
      class="link"
      type="button"
      :disabled="busy"
      @click="emit('help')"
    >
      {{ plan.helpLabel }}
    </button>

    <form class="stack" novalidate @submit.prevent="submit">
      <PasswordField
        id="secret"
        v-model="secret"
        :label="plan.secretLabel"
        :disabled="busy"
      />
      <p v-if="localError !== '' || error !== ''" class="alert" role="alert">
        {{ localError !== '' ? localError : error }}
      </p>
      <button class="btn btn-primary" type="submit" :disabled="busy">
        {{ busy ? 'Conectando…' : 'Conectar' }}
      </button>
    </form>
  </div>
</template>
