<script setup lang="ts">
import type { Component } from 'vue'

interface NavItem {
  name: string
  icon: Component
}

withDefaults(
  defineProps<{
    item: NavItem[]
    expanded?: boolean
  }>(),
  { expanded: false },
)
</script>

<template>
  <nav class="flex w-full flex-col gap-1 select-none">
    <div
      v-for="i in item"
      :key="i.name"
      :title="expanded ? undefined : i.name"
      :aria-label="i.name"
      class="flex h-14 w-full items-center gap-3 rounded-xl text-text-muted transition-colors hover:bg-primary-100/20 hover:text-text-hover font-medium"
    >
      <span class="flex w-8 shrink-0 items-center justify-center ml-2">
        <component :is="i.icon" class="size-6" />
      </span>
      <span v-if="expanded" class="whitespace-nowrap">{{ i.name }}</span>
    </div>
  </nav>
</template>
