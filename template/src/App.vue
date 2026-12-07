<script setup lang="ts">
import { computed, onBeforeUnmount, ref } from 'vue'
import Sidebar from '@/components/Sidebar.vue'
import { HomeIcon, DocumentTextIcon } from '@heroicons/vue/24/outline'
const router = [
  { name: 'Home', icon: HomeIcon },
  { name: 'Log', icon: DocumentTextIcon },
]

const isCollapsed = ref(true) // 固定折叠状态，由外部逻辑控制
const isHovering = ref(false) // 悬浮临时展开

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
  <div class="flex h-screen w-full overflow-hidden bg-bg">
    <!-- 最外层 -->

    <aside
      class="overflow-hidden px-2 py-4 transition-[width] duration-200 ease-out"
      :class="isExpanded ? 'w-64' : 'w-12'"
      @mouseenter="handleEnter"
      @mouseleave="handleLeave"
    >
      <div class="h-10">LOGO</div>
      <Sidebar :item="router" :expanded="isExpanded" />
    </aside>
    <main class="flex-1 min-w-0 flex flex-col">
      <div class="flex-1 min-h-0 pl-4">
        <div
          class="rounded-[18px] h-full p-6 overflow-auto backdrop-blur-lg bg-[rgba(255,255,255,0.22)] border border-[rgba(255,255,255,0.35)] backdrop-saturate-[1.60] shadow-[0_12px_32px_rgba(15,23,42,0.18)]"
        >
          内容
        </div>
      </div>
    </main>
  </div>
</template>

<style scoped></style>
