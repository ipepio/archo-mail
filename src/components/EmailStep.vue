<script setup lang="ts">
import { ref } from 'vue'
import type { Service } from '../api.ts'
import { signInButton } from '../flow.ts'
import ServiceIcon from './ServiceIcon.vue'

const props = defineProps<{
  email: string
  busy: boolean
  error: string
  /** Accesos que no necesitan escribir la dirección. */
  services: Service[]
}>()

const emit = defineEmits<{
  'update:email': [value: string]
  submit: []
  service: [service: Service]
}>()

const input = ref<HTMLInputElement | null>(null)

function onInput(event: Event): void {
  emit('update:email', (event.target as HTMLInputElement).value)
}

defineExpose({ focus: () => input.value?.focus() })
</script>

<template>
  <form class="stack" novalidate @submit.prevent="emit('submit')">
    <div class="field">
      <label for="email">Dirección de correo</label>
      <input
        id="email"
        ref="input"
        class="input"
        type="email"
        name="email"
        inputmode="email"
        autocomplete="email"
        autocapitalize="off"
        autocorrect="off"
        spellcheck="false"
        placeholder="nombre@ejemplo.com"
        :value="email"
        :aria-invalid="error !== ''"
        :aria-describedby="error !== '' ? 'email-error' : undefined"
        @input="onInput"
      />
    </div>
    <p v-if="error !== ''" id="email-error" class="alert" role="alert">{{ error }}</p>
    <button class="btn btn-primary" type="submit" :disabled="props.busy">
      {{ props.busy ? 'Buscando…' : 'Continuar' }}
    </button>
    <template v-if="props.services.length > 0">
      <p class="or"><span>o entra directamente</span></p>
      <button
        v-for="service in props.services"
        :key="service"
        class="btn btn-service-quiet"
        type="button"
        :disabled="props.busy"
        @click="emit('service', service)"
      >
        <ServiceIcon :service="service" />
        <span>{{ signInButton(service) }}</span>
      </button>
    </template>
  </form>
</template>
