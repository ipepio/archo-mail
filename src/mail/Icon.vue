<script setup lang="ts">
defineProps<{ name: string }>()
</script>

<template>
  <svg
    class="mail-icon"
    viewBox="0 0 16 16"
    width="16"
    height="16"
    fill="none"
    stroke="currentColor"
    stroke-width="1.5"
    stroke-linecap="round"
    stroke-linejoin="round"
    aria-hidden="true"
    focusable="false"
  >
    <template v-if="name === 'compose'">
      <path d="M2.5 13.5l.7-3L10.8 3a1.4 1.4 0 0 1 2 0l.2.2a1.4 1.4 0 0 1 0 2L5.5 12.8l-3 .7z" />
      <path d="M9.5 4.3l2.2 2.2" />
    </template>
    <template v-else-if="name === 'inbox'">
      <path d="M2 9.5l1.8-5h8.4L14 9.5v3.5H2z" />
      <path d="M2 9.5h3l.8 1.5h4.4l.8-1.5h3" />
    </template>
    <template v-else-if="name === 'unread'">
      <path d="M2 5h12v7H2z" />
      <path d="M2 5l6 4 6-4" />
      <circle cx="12.5" cy="3.5" r="1" />
    </template>
    <template v-else-if="name === 'star'">
      <path d="M8 2.2l1.8 3.7 4 .6-2.9 2.8.7 4L8 11.4l-3.6 1.9.7-4L2.2 6.5l4-.6z" />
    </template>
    <template v-else-if="name === 'draft'">
      <path d="M9.5 2.5H4a1 1 0 0 0-1 1v9a1 1 0 0 0 1 1h5" />
      <path d="M9.5 2.5L13 6v2.5" />
      <path d="M10 13.5l.4-1.8 3.1-3.1 1.4 1.4-3.1 3.1z" />
    </template>
    <template v-else-if="name === 'sent'">
      <path d="M14 2L7 9" />
      <path d="M14 2L9.5 14l-2.5-5L2 6.5z" />
    </template>
    <template v-else-if="name === 'refresh'">
      <path d="M13 8a5 5 0 1 1-1.5-3.6" />
      <path d="M13 2.5V5h-2.5" />
    </template>
    <template v-else-if="name === 'search'">
      <circle cx="7" cy="7" r="4" />
      <path d="M10 10l3.5 3.5" />
    </template>
    <template v-else-if="name === 'close'">
      <path d="M4 4l8 8M12 4l-8 8" />
    </template>
    <template v-else-if="name === 'back'">
      <path d="M10 3.5L5.5 8l4.5 4.5" />
    </template>
    <template v-else-if="name === 'reply'">
      <path d="M6.5 3.5L2.5 7.5l4 4" />
      <path d="M2.5 7.5H9a4 4 0 0 1 4 4v1" />
    </template>
    <template v-else-if="name === 'forward'">
      <path d="M9.5 3.5l4 4-4 4" />
      <path d="M13.5 7.5H7a4 4 0 0 0-4 4v1" />
    </template>
    <template v-else-if="name === 'mail'">
      <path d="M2 4.5h12v7H2z" />
      <path d="M2 4.5l6 4 6-4" />
    </template>
    <template v-else-if="name === 'attach'">
      <path d="M10.8 4.2L5.3 9.7a2.2 2.2 0 0 0 3.1 3.1l5.3-5.3a3.4 3.4 0 0 0-4.8-4.8L3.6 8a4.6 4.6 0 0 0 6.5 6.5l3.4-3.4" />
    </template>
    <template v-else-if="name === 'archive'">
      <path d="M2 3h12v3H2z" />
      <path d="M3 6v7h10V6" />
      <path d="M6.5 8.5h3" />
    </template>
    <template v-else-if="name === 'important'">
      <path d="M4 14V2.5" />
      <path d="M4 3h8.5l-2 3 2 3H4" />
    </template>
    <template v-else-if="name === 'spam'">
      <path d="M5.5 2h5L14 5.5v5L10.5 14h-5L2 10.5v-5z" />
      <path d="M8 5v3.5" />
      <path d="M8 11v.1" />
    </template>
    <template v-else-if="name === 'trash'">
      <path d="M2.5 4h11" />
      <path d="M6 4V2.5h4V4" />
      <path d="M4 4l.7 9.5h6.6L12 4" />
    </template>
    <template v-else-if="name === 'folder'">
      <path d="M2 12.5v-9h4.2l1.5 1.8H14v7.2z" />
    </template>
    <template v-else-if="name === 'chevron'">
      <path d="M4.5 6.5L8 10l3.5-3.5" />
    </template>
  </svg>
</template>
