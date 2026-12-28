<script setup lang="ts">
import { ref } from 'vue'

const props = defineProps<{
  email: string
  busy: boolean
  error: string
}>()

const emit = defineEmits<{
  'update:email': [value: string]
  submit: []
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
  </form>
</template>
