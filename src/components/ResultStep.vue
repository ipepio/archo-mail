<script setup lang="ts">
import { computed } from 'vue'
import type { Report } from '../api.ts'
import { resultChecks } from '../flow.ts'

const props = defineProps<{ report: Report }>()

const emit = defineEmits<{
  add: []
  done: []
}>()

const checks = computed(() => resultChecks(props.report))
</script>

<template>
  <div class="stack">
    <ul class="checks">
      <li v-for="check in checks" :key="check.key" class="check">
        <span class="check-mark" :class="check.ok ? 'mark-ok' : 'mark-warn'" aria-hidden="true">
          <svg v-if="check.ok" viewBox="0 0 16 16" width="16" height="16" focusable="false">
            <path
              fill="none"
              stroke="currentColor"
              stroke-width="2"
              stroke-linecap="round"
              stroke-linejoin="round"
              d="M3.5 8.5l3 3 6-7"
            />
          </svg>
          <svg v-else viewBox="0 0 16 16" width="16" height="16" focusable="false">
            <path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" d="M8 2.5v6" />
            <circle cx="8" cy="12.5" r="1" fill="currentColor" />
          </svg>
        </span>
        <span class="check-body">
          <span class="check-label">{{ check.label }}</span>
          <span class="check-detail">{{ check.detail }}</span>
        </span>
        <span class="check-status" :class="check.ok ? 'mark-ok' : 'mark-warn'">{{ check.status }}</span>
      </li>
    </ul>

    <div class="actions">
      <button class="btn" type="button" @click="emit('add')">Añadir otra cuenta</button>
      <button class="btn btn-primary" type="button" @click="emit('done')">Listo</button>
    </div>
  </div>
</template>
