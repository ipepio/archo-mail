<script setup lang="ts">
import type { AccessPlan } from '../flow.ts'
import ServiceIcon from './ServiceIcon.vue'

type Plan = Extract<AccessPlan, { kind: 'service' | 'missing' }>

defineProps<{
  plan: Plan
  busy: boolean
  error: string
}>()

const emit = defineEmits<{
  start: []
  appPassword: []
}>()
</script>

<template>
  <div v-if="plan.kind === 'service'" class="stack">
    <p class="lead">{{ plan.note }}</p>
    <p v-if="error !== ''" class="alert" role="alert">{{ error }}</p>
    <button class="btn btn-primary btn-service" type="button" :disabled="busy" @click="emit('start')">
      <ServiceIcon :service="plan.service" />
      <span>{{ plan.button }}</span>
    </button>
  </div>
  <div v-else class="stack">
    <p class="lead">{{ plan.detail }}</p>
    <p v-if="error !== ''" class="alert" role="alert">{{ error }}</p>
    <button
      v-if="plan.appPassword"
      class="btn btn-primary"
      type="button"
      :disabled="busy"
      @click="emit('appPassword')"
    >
      Usar una contraseña de aplicación
    </button>
  </div>
</template>
