<script setup lang="ts">
import { computed } from 'vue'
import { ChevronLeftIcon, ChevronRightIcon } from '@heroicons/vue/20/solid'

const props = withDefaults(
  defineProps<{
    page: number
    total: number
    size: number
    disabled?: boolean
  }>(),
  { disabled: false },
)

const emit = defineEmits<{ 'update:page': [value: number] }>()

const BTN =
  'flex h-8 min-w-8 items-center justify-center rounded-lg px-2 text-sm tabular-nums transition-colors disabled:pointer-events-none disabled:opacity-40'

const pageCount = computed(() => Math.max(1, Math.ceil(props.total / Math.max(1, props.size))))

const rangeStart = computed(() => (props.total === 0 ? 0 : (props.page - 1) * props.size + 1))
const rangeEnd = computed(() => Math.min(props.page * props.size, props.total))

/** 首页 … 当前±1 … 末页，中间用省略号折叠 */
const items = computed<(number | 'gap')[]>(() => {
  const count = pageCount.value
  const current = Math.min(Math.max(1, props.page), count)

  if (count <= 7) {
    return Array.from({ length: count }, (_, i) => i + 1)
  }

  const list: (number | 'gap')[] = [1]
  const left = Math.max(2, current - 1)
  const right = Math.min(count - 1, current + 1)

  if (left > 2) list.push('gap')
  for (let p = left; p <= right; p++) list.push(p)
  if (right < count - 1) list.push('gap')
  list.push(count)

  return list
})

function go(target: number) {
  const next = Math.min(Math.max(1, target), pageCount.value)
  if (props.disabled || next === props.page) return
  emit('update:page', next)
}
</script>

<template>
  <div class="flex flex-wrap items-center justify-between gap-3 select-none">
    <div class="flex items-center gap-1 text-text-muted">
      <button
        type="button"
        :class="[BTN, 'hover:bg-black/5 hover:text-text-hover']"
        :disabled="disabled || page <= 1"
        aria-label="上一页"
        @click="go(page - 1)"
      >
        <ChevronLeftIcon class="size-4" />
      </button>

      <template v-for="(item, idx) in items" :key="`${item}-${idx}`">
        <span v-if="item === 'gap'" class="w-6 text-center text-xs text-text-muted">…</span>
        <button
          v-else
          type="button"
          :class="[
            BTN,
            item === page
              ? 'bg-primary-100/20 font-semibold text-text-hover'
              : 'hover:bg-black/5 hover:text-text-hover',
          ]"
          :disabled="disabled"
          :aria-current="item === page ? 'page' : undefined"
          @click="go(item)"
        >
          {{ item }}
        </button>
      </template>

      <button
        type="button"
        :class="[BTN, 'hover:bg-black/5 hover:text-text-hover']"
        :disabled="disabled || page >= pageCount"
        aria-label="下一页"
        @click="go(page + 1)"
      >
        <ChevronRightIcon class="size-4" />
      </button>
    </div>

    <span class="text-xs tabular-nums text-text-muted">
      {{ rangeStart }}–{{ rangeEnd }} / 共 {{ total }} 条
    </span>
  </div>
</template>
