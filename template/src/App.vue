<script setup lang="ts">
import { computed, onBeforeUnmount, ref } from 'vue'
import axios from 'axios'
import Sidebar from '@/components/Sidebar.vue'
import { useRoute, useRouter } from 'vue-router'
import {
  DocumentTextIcon,
  Cog6ToothIcon,
  DocumentChartBarIcon,
  ArrowLeftStartOnRectangleIcon,
} from '@heroicons/vue/24/outline'
const navItems = [
  { name: 'Home', route: 'home', icon: DocumentChartBarIcon },
  { name: 'Log', route: 'log', icon: DocumentTextIcon },
  { name: 'Setting', route: 'setting', icon: Cog6ToothIcon },
]

const isCollapsed = ref(true) // 固定折叠状态，由外部逻辑控制
const isHovering = ref(false) // 悬浮临时展开
const route = useRoute()
const router = useRouter()

async function logout() {
  await axios.post('/api/logout')
  await router.replace('/login')
}

const isExpanded = computed(() => !isCollapsed.value || isHovering.value)

let expandTimer: ReturnType<typeof setTimeout> | undefined
let collapseTimer: ReturnType<typeof setTimeout> | undefined

function handleEnter() {
  clearTimeout(collapseTimer)
  expandTimer = setTimeout(() => {
    isHovering.value = true
  }, 30)
}

function handleLeave() {
  clearTimeout(expandTimer)
  collapseTimer = setTimeout(() => {
    isHovering.value = false
  }, 150)
}

onBeforeUnmount(() => {
  clearTimeout(expandTimer)
  clearTimeout(collapseTimer)
})
</script>

<template>
  <RouterView v-if="route.name === 'login'" />
  <div v-else class="flex h-screen w-full overflow-hidden bg-bg">
    <!-- 最外层 -->

    <aside
      class="flex h-full shrink-0 flex-col overflow-hidden py-4 pl-4 pr-0 transition-[width] duration-200 ease-out"
      :class="isExpanded ? 'w-64' : 'w-16'"
      @mouseenter="handleEnter"
      @mouseleave="handleLeave"
    >
      <div class="mb-6 flex h-10 items-center gap-3">
        <span class="flex w-12 shrink-0 items-center justify-center">
          <img
            src="/logo.webp"
            alt="ReLog"
            class="size-8 rounded-full object-cover ring-1 ring-black/5"
            draggable="false"
          />
        </span>
        <span
          v-if="isExpanded"
          class="min-w-0 truncate text-base font-semibold tracking-tight text-text-hover"
        >
          ReLog
        </span>
      </div>
      <Sidebar :item="navItems" :expanded="isExpanded" />
      <button
        type="button"
        class="mt-auto flex h-12 w-full items-center gap-3 rounded-xl text-sm font-medium text-text-muted transition-colors hover:bg-black/5 hover:text-text-hover"
        :title="isExpanded ? undefined : 'Sign out'"
        aria-label="Sign out"
        @click="logout"
      >
        <span class="flex w-12 shrink-0 items-center justify-center">
          <ArrowLeftStartOnRectangleIcon class="size-6" />
        </span>
        <span v-if="isExpanded" class="whitespace-nowrap">Sign out</span>
      </button>
    </aside>
    <main class="flex-1 min-w-0 flex flex-col">
      <div class="flex-1 min-h-0 pl-4">
        <div
          class="rounded-[18px] h-full p-6 overflow-auto backdrop-blur-lg bg-[rgba(255,255,255,0.22)] border border-[rgba(255,255,255,0.35)] backdrop-saturate-[1.60] shadow-[0_12px_32px_rgba(15,23,42,0.18)]"
        >
          <RouterView />
        </div>
      </div>
    </main>
  </div>
</template>

<style scoped></style>
