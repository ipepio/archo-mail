<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, ref } from 'vue'
import type { Api, Found, Manual, Report, Saved, Service } from './api.ts'
import {
  checkEmail,
  cleanEmail,
  errorText,
  manualHeading,
  planAccess,
  planAppPassword,
  planService,
  providerName,
  serviceName,
  statusText,
  type AccessPlan,
  type BusyKind,
  type ManualDraft,
} from './flow.ts'
import AccountsView from './components/AccountsView.vue'
import EmailStep from './components/EmailStep.vue'
import ManualForm from './components/ManualForm.vue'
import ResultStep from './components/ResultStep.vue'
import SecretStep from './components/SecretStep.vue'
import ServiceStep from './components/ServiceStep.vue'
import UnknownStep from './components/UnknownStep.vue'

type View =
  | { kind: 'email' }
  | { kind: 'access'; email: string; found: Found | null; plan: AccessPlan }
  | { kind: 'browser'; email: string; service: Service }
  | { kind: 'manual'; email: string; found: Found | null }
  | { kind: 'result'; report: Report }
  | { kind: 'accounts' }

const props = defineProps<{
  api: Api
  /** Dónde empezar: la lista, un alta nueva o volver a entrar en una cuenta. */
  start: 'accounts' | 'email' | Saved
  /** Hay un buzón al que volver. */
  canLeave: boolean
}>()
const emit = defineEmits<{ leave: [] }>()

const ready = ref(false)
const services = ref<Service[]>([])
const stack = ref<View[]>([{ kind: 'email' }])
const view = computed<View>(() => stack.value[stack.value.length - 1] ?? { kind: 'email' })
const email = ref('')
const busy = ref<BusyKind>('')
const error = ref('')
const accounts = ref<Saved[] | null>(null)
const confirming = ref<string | null>(null)
const rowError = ref<{ email: string; text: string } | null>(null)
const heading = ref<HTMLElement | null>(null)
const emailStep = ref<InstanceType<typeof EmailStep> | null>(null)

/** Cada respuesta guarda su turno; si cambia, la respuesta llegó tarde y se ignora. */
let generation = 0

const accessView = computed(() => (view.value.kind === 'access' ? view.value : null))

const servicePlan = computed(() => {
  const current = accessView.value
  if (current === null) return null
  return current.plan.kind === 'service' || current.plan.kind === 'missing' ? current.plan : null
})

const secretPlan = computed(() => {
  const current = accessView.value
  if (current === null) return null
  return current.plan.kind === 'app_password' ||
    current.plan.kind === 'bridge' ||
    current.plan.kind === 'password'
    ? current.plan
    : null
})

const unknownPlan = computed(() => {
  const current = accessView.value
  if (current === null) return null
  return current.plan.kind === 'unknown' ? current.plan : null
})

const manualFields = computed(() => {
  const current = view.value
  if (current.kind !== 'manual') {
    return { email: '', imap: '', smtp: '', starttls: true }
  }
  return {
    email: cleanEmail(current.email),
    imap: current.found?.imap ?? '',
    smtp: current.found?.smtp ?? '',
    starttls: current.found?.starttls ?? true,
  }
})

const headingText = computed(() => {
  if (!ready.value) return 'Correo'
  const current = view.value
  switch (current.kind) {
    case 'email':
      return 'Añade tu correo'
    case 'access':
      return current.plan.title
    case 'browser':
      return 'Termina de iniciar sesión en el navegador'
    case 'manual':
      return manualHeading()
    case 'result':
      return 'Cuenta añadida'
    case 'accounts':
      return 'Tus cuentas'
  }
})

const subtitleText = computed(() => {
  const current = view.value
  if (current.kind === 'email') {
    return services.value.length > 0
      ? 'Escribe tu dirección o entra con tu proveedor.'
      : 'Escribe tu dirección. Buscaremos cómo entrar en tu cuenta.'
  }
  if (current.kind === 'manual') return 'Escribe los servidores y la contraseña de tu cuenta.'
  if (current.kind === 'accounts') {
    const list = accounts.value
    return list !== null && list.length > 0 ? 'Las cuentas guardadas en este equipo.' : ''
  }
  return ''
})

const chipText = computed(() => {
  const current = view.value
  if (current.kind === 'access' || current.kind === 'browser') return current.email
  if (current.kind === 'result') return current.report.email
  return ''
})

const showManualLink = computed(() => {
  const current = view.value
  if (current.kind === 'email') return true
  if (current.kind === 'access') return current.plan.kind !== 'unknown'
  return false
})

const canGoBack = computed(() => {
  const current = view.value
  return current.kind === 'access' || current.kind === 'browser' || current.kind === 'manual'
})

const viewKey = computed(() => {
  const current = view.value
  if (current.kind === 'access') return `access-${current.plan.kind}`
  return current.kind
})

function focusView(): void {
  if (!ready.value) return
  if (view.value.kind === 'email') {
    emailStep.value?.focus()
    return
  }
  heading.value?.focus()
}

function clearRowState(): void {
  confirming.value = null
  rowError.value = null
}

function go(next: View): void {
  generation++
  error.value = ''
  clearRowState()
  stack.value.push(next)
  void nextTick(focusView)
}

function replace(next: View): void {
  generation++
  error.value = ''
  clearRowState()
  stack.value.splice(stack.value.length - 1, 1, next)
  void nextTick(focusView)
}

function reset(next: View): void {
  generation++
  error.value = ''
  clearRowState()
  stack.value = [next]
  void nextTick(focusView)
}

function back(): void {
  const current = view.value
  if (current.kind === 'browser') {
    cancelBrowser()
    return
  }
  if (!canGoBack.value) return
  // Sin esto, una conexión que termine después de volver añadiría la cuenta.
  if (busy.value === 'connect') props.api.cancel().catch(() => {})
  generation++
  error.value = ''
  clearRowState()
  busy.value = ''
  stack.value.pop()
  void nextTick(focusView)
}

function onKey(event: KeyboardEvent): void {
  if (event.key !== 'Escape' || event.defaultPrevented || event.isComposing) return
  if (!canGoBack.value) return
  event.preventDefault()
  back()
}

function setEmail(value: string): void {
  email.value = value
}

async function submitEmail(): Promise<void> {
  if (busy.value !== '') return
  const address = cleanEmail(email.value)
  error.value = ''
  const problem = checkEmail(address)
  if (problem !== null) {
    error.value = problem
    emailStep.value?.focus()
    return
  }
  const token = ++generation
  busy.value = 'discover'
  try {
    const found = await props.api.discover(address)
    if (token !== generation) return
    busy.value = ''
    email.value = address
    const plan = planAccess(found, services.value)
    go({ kind: 'access', email: address, found, plan })
    // El navegador es el único camino: no hace falta otro botón que diga lo mismo.
    if (plan.kind === 'service') void signIn(plan.service)
  } catch (failure) {
    if (token !== generation) return
    busy.value = ''
    error.value = errorText(failure)
  }
}

function startFromCard(): void {
  const current = view.value
  if (current.kind !== 'access' || current.plan.kind !== 'service') return
  void signIn(current.plan.service)
}

async function signIn(service: Service): Promise<void> {
  if (busy.value !== '') return
  const current = view.value
  if (current.kind !== 'access' && current.kind !== 'email') return
  // Desde el primer paso se elige la cuenta en la página del proveedor.
  const address = current.kind === 'access' ? current.email : ''
  go({ kind: 'browser', email: address, service })
  busy.value = 'signin'
  const token = ++generation
  try {
    const report = await props.api.signIn(service, address)
    if (token !== generation) return
    busy.value = ''
    reset({ kind: 'result', report })
  } catch (failure) {
    if (token !== generation) return
    busy.value = ''
    generation++
    error.value = errorText(failure)
    stack.value.pop()
    void nextTick(focusView)
  }
}

function cancelBrowser(): void {
  generation++
  busy.value = ''
  error.value = ''
  stack.value.pop()
  void nextTick(focusView)
  props.api.cancel().catch(() => {})
}

function chooseShortcut(service: Service): void {
  if (busy.value !== '') return
  const current = view.value
  if (current.kind !== 'access') return
  const plan = planService(service, services.value, current.found?.name)
  const address = current.email
  const found = current.found
  replace({ kind: 'access', email: address, found, plan })
  if (plan.kind === 'service') void signIn(service)
}

function useAppPassword(): void {
  if (busy.value !== '') return
  const current = view.value
  if (current.kind !== 'access') return
  if (current.found === null) {
    go({ kind: 'manual', email: current.email, found: null })
    return
  }
  const name = current.found.name
  replace({
    kind: 'access',
    email: current.email,
    found: current.found,
    plan: planAppPassword(name, current.found.help),
  })
}

function connectSecret(secret: string): void {
  const current = view.value
  if (current.kind !== 'access' || current.found === null) return
  const found = current.found
  void connectWith(found, {
    email: current.email,
    secret,
    imap: found.imap,
    smtp: found.smtp,
    starttls: found.starttls,
  })
}

function onManualConnect(draft: ManualDraft): void {
  const current = view.value
  const found = current.kind === 'manual' || current.kind === 'access' ? current.found : null
  void connectWith(found, draft)
}

async function connectWith(found: Found | null, draft: ManualDraft): Promise<void> {
  if (busy.value !== '') return
  const account: Manual = {
    email: draft.email,
    name: providerName(draft.email, found),
    secret: draft.secret,
    imap: draft.imap,
    smtp: draft.smtp,
    starttls: draft.starttls,
  }
  const token = ++generation
  error.value = ''
  busy.value = 'connect'
  try {
    const report = await props.api.connect(account)
    if (token !== generation) return
    busy.value = ''
    reset({ kind: 'result', report })
  } catch (failure) {
    if (token !== generation) return
    busy.value = ''
    error.value = errorText(failure)
  }
}

function openManual(): void {
  if (busy.value !== '') return
  const current = view.value
  const address = current.kind === 'access' ? current.email : cleanEmail(email.value)
  const found = current.kind === 'access' ? current.found : null
  go({ kind: 'manual', email: address, found })
}

async function openHelp(): Promise<void> {
  const current = view.value
  if (current.kind !== 'access' || busy.value !== '') return
  const token = ++generation
  error.value = ''
  busy.value = 'help'
  try {
    await props.api.openHelp(current.email)
    if (token !== generation) return
    busy.value = ''
  } catch (failure) {
    if (token !== generation) return
    busy.value = ''
    error.value = errorText(failure)
  }
}

function addAnother(): void {
  email.value = ''
  reset({ kind: 'email' })
}

function finish(): void {
  emit('leave')
}

async function loadAccounts(): Promise<void> {
  const token = ++generation
  error.value = ''
  accounts.value = null
  busy.value = 'accounts'
  try {
    const list = await props.api.accounts()
    if (token !== generation) return
    busy.value = ''
    accounts.value = list
  } catch (failure) {
    if (token !== generation) return
    busy.value = ''
    accounts.value = []
    error.value = errorText(failure)
  }
}

function addFromAccounts(): void {
  email.value = ''
  reset({ kind: 'email' })
}

function enterAccount(account: Saved): void {
  if (busy.value !== '') return
  email.value = account.email
  const plan = planAccess(account.found, services.value)
  go({ kind: 'access', email: account.email, found: account.found, plan })
  if (plan.kind === 'service') void signIn(plan.service)
}

function askRemove(address: string): void {
  if (busy.value !== '') return
  rowError.value = null
  confirming.value = address
}

function cancelRemove(): void {
  confirming.value = null
}

async function removeAccount(address: string): Promise<void> {
  if (busy.value !== '') return
  rowError.value = null
  const token = ++generation
  busy.value = 'forget'
  try {
    await props.api.forget(address)
    if (token !== generation) return
    busy.value = ''
    confirming.value = null
    const list = accounts.value
    if (list !== null) accounts.value = list.filter((account) => account.email !== address)
  } catch (failure) {
    if (token !== generation) return
    busy.value = ''
    rowError.value = { email: address, text: errorText(failure) }
  }
}

onMounted(async () => {
  window.addEventListener('keydown', onKey)
  services.value = await props.api.services().catch(() => [])
  ready.value = true
  if (props.start === 'accounts') {
    reset({ kind: 'accounts' })
    void loadAccounts()
  } else {
    reset({ kind: 'email' })
    if (props.start !== 'email') enterAccount(props.start)
  }
})

onBeforeUnmount(() => window.removeEventListener('keydown', onKey))
</script>

<template>
  <main class="app">
    <section class="card" aria-labelledby="flow-title">
      <button v-if="canGoBack" class="link quiet back" type="button" @click="back">Volver</button>
      <button
        v-else-if="ready && canLeave && view.kind !== 'result'"
        class="link quiet back"
        type="button"
        @click="finish"
      >
        Volver al correo
      </button>

      <header class="head">
        <h1 id="flow-title" ref="heading" class="title" tabindex="-1">{{ headingText }}</h1>
        <p v-if="subtitleText !== ''" class="subtitle">{{ subtitleText }}</p>
        <p v-if="chipText !== ''" class="chip">{{ chipText }}</p>
      </header>

      <p v-if="!ready" class="status" role="status">Cargando…</p>

      <div v-else :key="viewKey" class="view">
        <EmailStep
          v-if="view.kind === 'email'"
          ref="emailStep"
          :email="email"
          :busy="busy === 'discover'"
          :error="error"
          :services="services"
          @service="signIn"
          @update:email="setEmail"
          @submit="submitEmail"
        />

        <ServiceStep
          v-else-if="servicePlan !== null"
          :plan="servicePlan"
          :busy="busy !== ''"
          :error="error"
          @start="startFromCard"
          @app-password="useAppPassword"
        />

        <SecretStep
          v-else-if="secretPlan !== null"
          :plan="secretPlan"
          :busy="busy !== ''"
          :error="error"
          @connect="connectSecret"
          @help="openHelp"
        />

        <UnknownStep
          v-else-if="unknownPlan !== null"
          :plan="unknownPlan"
          :email="view.kind === 'access' ? view.email : ''"
          :busy="busy !== ''"
          :error="error"
          @shortcut="chooseShortcut"
          @connect="onManualConnect"
        />

        <ManualForm
          v-else-if="view.kind === 'manual'"
          :email="manualFields.email"
          :imap="manualFields.imap"
          :smtp="manualFields.smtp"
          :starttls="manualFields.starttls"
          :busy="busy !== ''"
          :error="error"
          @connect="onManualConnect"
        />

        <section v-else-if="view.kind === 'browser'" class="stack">
          <p class="lead">
            Se abrió la página de {{ serviceName(view.service) }}. Cuando termines de entrar, esta
            ventana se actualizará sola.
          </p>
          <button class="btn btn-primary" type="button" @click="cancelBrowser">Cancelar</button>
        </section>

        <ResultStep
          v-else-if="view.kind === 'result'"
          :report="view.report"
          @add="addAnother"
          @done="finish"
        />

        <AccountsView
          v-else-if="view.kind === 'accounts'"
          :accounts="accounts"
          :error="error"
          :busy="busy !== ''"
          :confirming="confirming"
          :row-error="rowError"
          @retry="loadAccounts"
          @add="addFromAccounts"
          @enter="enterAccount"
          @ask-remove="askRemove"
          @cancel-remove="cancelRemove"
          @remove="removeAccount"
        />
      </div>

      <button
        v-if="ready && showManualLink"
        class="link quiet manual"
        type="button"
        @click="openManual"
      >
        Configuración manual
      </button>

      <p class="sr-only" role="status" aria-live="polite">{{ statusText(busy) }}</p>
    </section>
  </main>
</template>
