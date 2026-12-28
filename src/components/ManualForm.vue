<script setup lang="ts">
import { ref, useId, watch } from 'vue'
import type { ManualDraft } from '../flow.ts'
import { checkEmail, cleanEmail } from '../flow.ts'
import PasswordField from './PasswordField.vue'

const props = defineProps<{
  email: string
  imap: string
  smtp: string
  starttls: boolean
  busy: boolean
  error: string
}>()

const emit = defineEmits<{ connect: [draft: ManualDraft] }>()

const uid = useId()
const emailValue = ref(props.email)
const imapValue = ref(props.imap)
const smtpValue = ref(props.smtp)
const secure = ref(props.starttls)
const secret = ref('')
const localError = ref('')

watch(secret, () => {
  localError.value = ''
})

function submit(): void {
  if (props.busy) return
  localError.value = ''

  const email = cleanEmail(emailValue.value)
  const problem = checkEmail(email)
  if (problem !== null) {
    localError.value = problem
    return
  }
  if (imapValue.value.trim() === '' || smtpValue.value.trim() === '') {
    localError.value = 'Escribe el servidor de entrada y el de salida.'
    return
  }
  if (secret.value.trim() === '') {
    localError.value = 'Escribe la contraseña de la cuenta.'
    return
  }

  emit('connect', {
    email,
    secret: secret.value,
    imap: imapValue.value.trim(),
    smtp: smtpValue.value.trim(),
    starttls: secure.value,
  })
}
</script>

<template>
  <form class="stack" novalidate @submit.prevent="submit">
    <div class="field">
      <label :for="`${uid}-email`">Dirección de correo</label>
      <input
        :id="`${uid}-email`"
        v-model="emailValue"
        class="input"
        type="email"
        inputmode="email"
        autocomplete="email"
        autocapitalize="off"
        autocorrect="off"
        spellcheck="false"
        placeholder="nombre@ejemplo.com"
      />
    </div>

    <div class="field">
      <label :for="`${uid}-imap`">Servidor de entrada</label>
      <input
        :id="`${uid}-imap`"
        v-model="imapValue"
        class="input"
        type="text"
        autocomplete="off"
        autocapitalize="off"
        autocorrect="off"
        spellcheck="false"
        placeholder="imap.ejemplo.com"
      />
    </div>

    <div class="field">
      <label :for="`${uid}-smtp`">Servidor de salida</label>
      <input
        :id="`${uid}-smtp`"
        v-model="smtpValue"
        class="input"
        type="text"
        autocomplete="off"
        autocapitalize="off"
        autocorrect="off"
        spellcheck="false"
        placeholder="smtp.ejemplo.com"
      />
    </div>

    <fieldset class="field">
      <legend>Seguridad</legend>
      <div class="seg">
        <label class="seg-option">
          <input
            type="radio"
            :name="`${uid}-security`"
            :value="true"
            :checked="secure === true"
            @change="secure = true"
          />
          <span>STARTTLS</span>
        </label>
        <label class="seg-option">
          <input
            type="radio"
            :name="`${uid}-security`"
            :value="false"
            :checked="secure === false"
            @change="secure = false"
          />
          <span>TLS directo</span>
        </label>
      </div>
    </fieldset>

    <PasswordField
      :id="`${uid}-secret`"
      v-model="secret"
      label="Contraseña"
      :disabled="busy"
    />

    <p v-if="localError !== '' || error !== ''" class="alert" role="alert">
      {{ localError !== '' ? localError : error }}
    </p>

    <button class="btn btn-primary" type="submit" :disabled="busy">
      {{ busy ? 'Conectando…' : 'Conectar' }}
    </button>
  </form>
</template>
