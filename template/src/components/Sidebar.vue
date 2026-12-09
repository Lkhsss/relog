<script setup lang="ts">
import type { Component } from 'vue'
import { computed, onMounted, ref } from 'vue'
import { useRoute } from 'vue-router'

interface NavItem {
  name: string
  route: string
  icon: Component
}

const props = withDefaults(
  defineProps<{
    item: NavItem[]
    expanded?: boolean
  }>(),
  { expanded: false },
)

const route = useRoute()

/** h-14 = 56px，gap-1 = 4px，指示块每次移动 60px */
const ITEM_HEIGHT = 56
const GAP = 4

const activeIndex = computed(() => props.item.findIndex((i) => i.route === route.name))

/** 首次挂载不播放滑动动画，避免进场时从 0 位滑出 */
const isReady = ref(false)
onMounted(() => {
  requestAnimationFrame(() => {
    requestAnimationFrame(() => {
      isReady.value = true
    })
  })
})

const indicatorStyle = computed(() => ({
  transform: `translate3d(0, ${Math.max(activeIndex.value, 0) * (ITEM_HEIGHT + GAP)}px, 0)`,
  // 只对 transform / width 做过渡，不做 opacity 过渡，避免任何淡入淡出闪烁
  transition: isReady.value
    ? 'transform 480ms cubic-bezier(0.34, 1.5, 0.5, 1), width 200ms ease-out'
    : 'none',
}))
</script>

<template>
  <nav class="relative flex w-full flex-col gap-1 select-none">
    <!-- 滑动激活块：整块蓝色只由此元素提供，hover 不再叠蓝色，避免闪烁 -->
    <div
      aria-hidden="true"
      class="pointer-events-none absolute top-0 left-0 h-14 rounded-xl bg-primary-100/20"
      :class="[expanded ? 'w-full' : 'w-12', activeIndex < 0 ? 'opacity-0' : 'opacity-100']"
      :style="indicatorStyle"
    />

    <router-link
      v-for="(i, idx) in item"
      :key="i.name"
      :to="{ name: i.route }"
      :title="expanded ? undefined : i.name"
      :aria-label="i.name"
      class="relative z-10 flex h-14 w-full items-center gap-3 rounded-xl transition-colors no-underline font-medium"
      :class="[
        activeIndex === idx ? 'text-text-hover' : 'text-text-muted',
        activeIndex === idx ? '' : 'hover:bg-black/5 hover:text-text-hover',
      ]"
    >
      <span class="flex w-12 shrink-0 items-center justify-center">
        <component
          :is="i.icon"
          class="size-6 transition-transform duration-500 ease-[cubic-bezier(0.34,1.56,0.64,1)]"
          :class="activeIndex === idx ? 'scale-110' : 'scale-100'"
        />
      </span>
      <span v-if="expanded" class="min-w-0 truncate whitespace-nowrap">{{ i.name }}</span>
    </router-link>
  </nav>
</template>

<style scoped>
@media (prefers-reduced-motion: reduce) {
  nav > div {
    transition: none !important;
  }
}
</style>
