<script setup lang="ts">
import { ref } from 'vue'

defineProps<{
  id: string
  label: string
  modelValue: string
  hint?: string
  disabled?: boolean
}>()

const emit = defineEmits<{ 'update:modelValue': [value: string] }>()

const visible = ref(false)
const input = ref<HTMLInputElement | null>(null)

function onInput(event: Event): void {
  emit('update:modelValue', (event.target as HTMLInputElement).value)
}

defineExpose({ focus: () => input.value?.focus() })
</script>

<template>
  <div class="field">
    <label :for="id">{{ label }}</label>
    <div class="secret">
      <input
        :id="id"
        ref="input"
        class="input"
        :type="visible ? 'text' : 'password'"
        :value="modelValue"
        :disabled="disabled"
        autocomplete="off"
        autocapitalize="off"
        autocorrect="off"
        spellcheck="false"
        :aria-describedby="hint ? `${id}-hint` : undefined"
        @input="onInput"
      />
      <button
        class="reveal"
        type="button"
        :aria-label="visible ? 'Ocultar contraseña' : 'Mostrar contraseña'"
        :aria-controls="id"
        @click="visible = !visible"
      >
        {{ visible ? 'Ocultar' : 'Mostrar' }}
      </button>
    </div>
    <p v-if="hint" :id="`${id}-hint`" class="hint">{{ hint }}</p>
  </div>
</template>
