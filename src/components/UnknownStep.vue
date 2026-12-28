<script setup lang="ts">
import type { Service } from '../api.ts'
import type { AccessPlan, ManualDraft } from '../flow.ts'
import ManualForm from './ManualForm.vue'
import ServiceIcon from './ServiceIcon.vue'

type Plan = Extract<AccessPlan, { kind: 'unknown' }>

const props = defineProps<{
  plan: Plan
  email: string
  busy: boolean
  error: string
}>()

const emit = defineEmits<{
  shortcut: [service: Service]
  connect: [draft: ManualDraft]
}>()

function onConnect(draft: ManualDraft): void {
  emit('connect', draft)
}
</script>

<template>
  <div class="stack">
    <p class="lead">{{ props.plan.detail }}</p>

    <div class="shortcuts">
      <button
        v-for="shortcut in props.plan.shortcuts"
        :key="shortcut.service"
        class="btn"
        type="button"
        :disabled="busy"
        @click="emit('shortcut', shortcut.service)"
      >
        <ServiceIcon :service="shortcut.service" />
        <span>{{ shortcut.label }}</span>
      </button>
    </div>

    <h2 class="section-title">Configuración manual</h2>
    <ManualForm
      :email="email"
      imap=""
      smtp=""
      :starttls="true"
      :busy="busy"
      :error="error"
      @connect="onConnect"
    />
  </div>
</template>
