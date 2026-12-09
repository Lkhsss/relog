<script setup lang="ts">
import axios from 'axios'
import { computed, onMounted, ref, watch } from 'vue'
import { ArrowPathIcon } from '@heroicons/vue/20/solid'

type LevelName = 'fatal' | 'error' | 'warn' | 'info' | 'debug' | 'trace' | 'unknown'
type Granularity = 'hour' | 'day' | 'week' | 'month'

interface Bucket {
  /** 桶起点：hour 为 YYYY-MM-DDTHH:00:00，day/week 为 YYYY-MM-DD，month 为 YYYY-MM */
  date: string
  total: number
  levels: Record<string, number>
}

interface Stats {
  total: number
  byLevel: Record<string, number>
  buckets: Bucket[]
  apps: number
  hosts: number
}

const RANGES = [
  { key: 'today', label: '今天', days: 1, bucket: 'hour' },
  { key: '3d', label: '3 天', days: 3, bucket: 'day' },
  { key: '7d', label: '7 天', days: 7, bucket: 'day' },
  { key: '1m', label: '1 月', days: 30, bucket: 'day' },
  { key: '3m', label: '3 月', days: 90, bucket: 'week' },
] as const

type RangeKey = (typeof RANGES)[number]['key']

type RangeOption = (typeof RANGES)[number]

/** 图例/明细展示顺序：越靠前越严重 */
const LEVEL_ORDER: LevelName[] = ['fatal', 'error', 'warn', 'info', 'debug', 'trace', 'unknown']

/** 堆叠顺序：从柱子底部往上 */
const STACK_ORDER: LevelName[] = ['unknown', 'trace', 'debug', 'info', 'warn', 'error', 'fatal']

const LEVEL_LABEL: Record<LevelName, string> = {
  fatal: 'Fatal',
  error: 'Error',
  warn: 'Warn',
  info: 'Info',
  debug: 'Debug',
  trace: 'Trace',
  unknown: '未知',
}

const LEVEL_COLOR: Record<LevelName, { bar: string; dot: string; text: string }> = {
  fatal: { bar: 'bg-rose-700', dot: 'bg-rose-700', text: 'text-rose-700' },
  error: { bar: 'bg-rose-500', dot: 'bg-rose-500', text: 'text-rose-600' },
  warn: { bar: 'bg-amber-500', dot: 'bg-amber-500', text: 'text-amber-700' },
  info: { bar: 'bg-emerald-500', dot: 'bg-emerald-500', text: 'text-emerald-700' },
  debug: { bar: 'bg-sky-500', dot: 'bg-sky-500', text: 'text-sky-700' },
  trace: { bar: 'bg-slate-400', dot: 'bg-slate-400', text: 'text-slate-600' },
  unknown: { bar: 'bg-slate-300', dot: 'bg-slate-300', text: 'text-slate-500' },
}

const BUCKET_LABEL: Record<Granularity, string> = {
  hour: '每小时',
  day: '每日',
  week: '每周',
  month: '每月',
}

const range = ref<RangeKey>('7d')
const allTotal = ref(0)
const stats = ref<Stats | null>(null)
const loading = ref(false)
const error = ref('')
const activeIndex = ref(0)

const currentRange = computed<RangeOption>(
  () => RANGES.find((r) => r.key === range.value) ?? RANGES[2],
)

const granularity = computed<Granularity>(() => currentRange.value.bucket)

/* ---------- 时间工具 ---------- */

function pad(n: number): string {
  return String(n).padStart(2, '0')
}

function dayKey(date: Date): string {
  return `${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())}`
}

function rangeBounds(): { start: Date; end: Date } {
  const now = new Date()
  const start = new Date(now.getFullYear(), now.getMonth(), now.getDate())
  start.setDate(start.getDate() - (currentRange.value.days - 1))
  return { start, end: now }
}

/** 周一为起点 */
function startOfWeek(date: Date): Date {
  const cursor = new Date(date.getFullYear(), date.getMonth(), date.getDate())
  const shift = (cursor.getDay() + 6) % 7
  cursor.setDate(cursor.getDate() - shift)
  return cursor
}

/** 生成区间内连续的分桶键，保证图表不缺柱 */
function bucketKeys(start: Date, end: Date, g: Granularity): string[] {
  const keys: string[] = []

  if (g === 'hour') {
    const cursor = new Date(start)
    cursor.setMinutes(0, 0, 0)
    while (cursor.getTime() <= end.getTime()) {
      keys.push(`${dayKey(cursor)}T${pad(cursor.getHours())}:00:00`)
      cursor.setHours(cursor.getHours() + 1)
    }
    return keys
  }

  if (g === 'day') {
    const cursor = new Date(start.getFullYear(), start.getMonth(), start.getDate())
    while (cursor.getTime() <= end.getTime()) {
      keys.push(dayKey(cursor))
      cursor.setDate(cursor.getDate() + 1)
    }
    return keys
  }

  if (g === 'week') {
    const cursor = startOfWeek(start)
    while (cursor.getTime() <= end.getTime()) {
      keys.push(dayKey(cursor))
      cursor.setDate(cursor.getDate() + 7)
    }
    return keys
  }

  const cursor = new Date(start.getFullYear(), start.getMonth(), 1)
  while (cursor.getTime() <= end.getTime()) {
    keys.push(`${cursor.getFullYear()}-${pad(cursor.getMonth() + 1)}`)
    cursor.setMonth(cursor.getMonth() + 1)
  }
  return keys
}

/* ---------- 数据获取 ---------- */

function emptyLevels(): Record<string, number> {
  return { fatal: 0, error: 0, warn: 0, info: 0, debug: 0, trace: 0, unknown: 0 }
}

/** 请求聚合接口，并把稀疏的桶补齐成连续序列 */
async function fetchStats(): Promise<Stats> {
  const { start, end } = rangeBounds()
  const g = granularity.value

  const { data } = await axios.get('/api/stats', {
    params: {
      start: start.toISOString(),
      end: end.toISOString(),
      bucket: g,
      offset: new Date().getTimezoneOffset(),
    },
  })

  const byLevel: Record<string, number> = { ...emptyLevels(), ...(data?.by_level ?? {}) }

  const map = new Map<string, Bucket>()
  for (const item of data?.buckets ?? []) {
    if (!item?.date) continue
    map.set(item.date, {
      date: item.date,
      total: Number(item.total) || 0,
      levels: { ...emptyLevels(), ...(item.levels ?? {}) },
    })
  }

  const buckets = bucketKeys(start, end, g).map(
    (date) => map.get(date) ?? { date, total: 0, levels: emptyLevels() },
  )

  return {
    total: Number(data?.total) || 0,
    byLevel,
    buckets,
    apps: Number(data?.apps) || 0,
    hosts: Number(data?.hosts) || 0,
  }
}

/** 默认选中最后一个有数据的分桶，避免详情面板一开始就是空的 */
function defaultActiveIndex(list: Bucket[]): number {
  for (let i = list.length - 1; i >= 0; i--) {
    if ((list[i]?.total ?? 0) > 0) return i
  }
  return Math.max(0, list.length - 1)
}

async function load() {
  loading.value = true
  error.value = ''
  try {
    const [total, rangeStats] = await Promise.all([
      axios.get<number>('/api/count').then((r) => Number(r.data) || 0),
      fetchStats(),
    ])
    allTotal.value = total
    stats.value = rangeStats
    activeIndex.value = defaultActiveIndex(rangeStats.buckets)
  } catch (e) {
    error.value = e instanceof Error ? e.message : '加载失败'
  } finally {
    loading.value = false
  }
}

onMounted(load)
watch(range, load)

/* ---------- 展示派生数据 ---------- */

const buckets = computed<Bucket[]>(() => stats.value?.buckets ?? [])

const maxBucket = computed(() => Math.max(1, ...buckets.value.map((b) => b.total)))

/** 桶少时放宽单根柱子的最大宽度，让柱子自然撑满可用宽度（仅在超宽屏才会生效） */
const barMaxWidth = computed(() => {
  const count = buckets.value.length
  if (count <= 3) return '380px'
  if (count <= 7) return '210px'
  if (count <= 14) return '120px'
  if (count <= 31) return '60px'
  return '36px'
})

const activeBucket = computed<Bucket | undefined>(() => buckets.value[activeIndex.value])

const activeBreakdown = computed(() =>
  LEVEL_ORDER.map((level) => ({
    level,
    count: activeBucket.value?.levels[level] ?? 0,
  })).filter((item) => item.count > 0),
)

const critical = computed(
  () => (stats.value?.byLevel.fatal ?? 0) + (stats.value?.byLevel.error ?? 0),
)

const criticalRate = computed(() => {
  const total = stats.value?.total ?? 0
  return total === 0 ? 0 : Math.round((critical.value / total) * 100)
})

const activeDays = computed(() => buckets.value.filter((b) => b.total > 0).length)

const cards = computed(() => [
  {
    label: '日志总数',
    value: allTotal.value,
    hint: '全部历史',
    tone: 'text-text-hover',
  },
  {
    label: '区间日志',
    value: stats.value?.total ?? 0,
    hint: `${currentRange.value.label}内`,
    tone: 'text-text-hover',
  },
  {
    label: '需关注',
    value: critical.value,
    hint: `Fatal + Error，占 ${criticalRate.value}%`,
    tone: critical.value > 0 ? 'text-rose-600' : 'text-text-hover',
  },
  {
    label: '覆盖应用',
    value: stats.value?.apps ?? 0,
    hint: `${stats.value?.hosts ?? 0} 台主机`,
    tone: 'text-text-hover',
  },
])

function barHeight(bucket: Bucket): string {
  return `${(bucket.total / maxBucket.value) * 100}%`
}

function segmentHeight(bucket: Bucket, level: LevelName): string {
  if (bucket.total === 0) return '0%'
  return `${((bucket.levels[level] ?? 0) / bucket.total) * 100}%`
}

function bucketLabel(bucket: Bucket): string {
  const g = granularity.value
  if (g === 'hour') return bucket.date.slice(11, 16)
  if (g === 'month') return bucket.date.slice(5)
  return bucket.date.slice(5)
}

const WEEKDAYS = ['周日', '周一', '周二', '周三', '周四', '周五', '周六']

function activeDateLabel(bucket: Bucket | undefined): string {
  if (!bucket) return '-'
  const g = granularity.value

  if (g === 'hour') {
    const date = new Date(bucket.date.replace(' ', 'T'))
    return `${dayKey(date)} ${pad(date.getHours())}:00`
  }

  if (g === 'month') {
    const [year, month] = bucket.date.split('-')
    return `${year} 年 ${month} 月`
  }

  const date = new Date(`${bucket.date}T00:00:00`)
  const week = WEEKDAYS[date.getDay()]
  if (g === 'week') return `${bucket.date} 起一周`
  return `${bucket.date} ${week}`
}

const activeUnit = computed(() => {
  const g = granularity.value
  return g === 'hour'
    ? '有数据小时'
    : g === 'month'
      ? '有数据月份'
      : g === 'week'
        ? '有数据周'
        : '有数据天数'
})

const fmt = (value: number) => value.toLocaleString('zh-CN')
</script>

<template>
  <div class="flex h-full min-h-0 flex-col gap-4 overflow-auto">
    <!-- 顶部：标题 + 时间范围 -->
    <div class="flex flex-wrap items-center justify-between gap-3">
      <div>
        <h1 class="text-lg font-semibold text-text-hover">概览</h1>
        <p class="mt-0.5 text-xs text-text-muted">统计基于服务端入库时间（本地时区）</p>
      </div>

      <div class="flex items-center gap-2">
        <div class="flex rounded-lg bg-white/60 p-0.5 ring-1 ring-black/5 ring-inset">
          <button
            v-for="item in RANGES"
            :key="item.key"
            type="button"
            class="rounded-md px-2.5 py-1 text-xs transition-colors"
            :class="
              range === item.key
                ? 'bg-primary-100/20 font-medium text-text-hover'
                : 'text-text-muted hover:bg-black/5 hover:text-text-hover'
            "
            :aria-pressed="range === item.key"
            @click="range = item.key"
          >
            {{ item.label }}
          </button>
        </div>

        <button
          type="button"
          class="flex size-7 items-center justify-center rounded-lg text-text-muted transition-colors hover:bg-black/5 hover:text-text-hover disabled:opacity-40"
          :disabled="loading"
          aria-label="刷新"
          title="刷新"
          @click="load"
        >
          <ArrowPathIcon class="size-4" :class="loading ? 'animate-spin' : ''" />
        </button>
      </div>
    </div>

    <p v-if="error" class="rounded-xl bg-rose-500/10 px-3 py-2 text-sm text-rose-600">
      加载失败：{{ error }}
    </p>

    <!-- KPI 卡片 -->
    <div class="grid grid-cols-2 gap-3 xl:grid-cols-4">
      <div
        v-for="card in cards"
        :key="card.label"
        class="rounded-2xl border border-white/60 bg-white/50 p-4 shadow-sm shadow-black/5 backdrop-blur"
      >
        <p class="text-xs text-text-muted">{{ card.label }}</p>
        <p class="mt-1 text-2xl font-semibold tabular-nums" :class="card.tone">
          {{ fmt(card.value) }}
        </p>
        <p class="mt-0.5 text-[11px] text-text-muted/80">{{ card.hint }}</p>
      </div>
    </div>

    <!-- 图表卡片 -->
    <div
      class="flex min-h-0 flex-1 flex-col gap-4 rounded-2xl border border-white/60 bg-white/50 p-4 shadow-sm shadow-black/5 backdrop-blur"
    >
      <div class="flex flex-wrap items-center justify-between gap-2">
        <h2 class="text-sm font-medium text-text-hover">{{ BUCKET_LABEL[granularity] }}日志量</h2>
        <ul class="flex flex-wrap items-center gap-x-3 gap-y-1">
          <li
            v-for="level in LEVEL_ORDER"
            :key="level"
            class="flex items-center gap-1 text-[11px] text-text-muted"
          >
            <span class="size-2 rounded-sm" :class="LEVEL_COLOR[level].dot" />
            {{ LEVEL_LABEL[level] }}
          </li>
        </ul>
      </div>

      <div class="flex min-h-65 flex-1 flex-col gap-4 lg:flex-row">
        <!-- 柱状图 -->
        <div class="flex min-h-50 min-w-0 flex-1 flex-col">
          <div
            class="relative flex h-full min-h-45 items-end justify-between gap-1.5 overflow-hidden"
          >
            <div
              v-for="(bucket, index) in buckets"
              :key="bucket.date"
              class="group relative flex h-full w-full min-w-0 cursor-default flex-col justify-end"
              :style="{ maxWidth: barMaxWidth }"
              @mouseenter="activeIndex = index"
              @focusin="activeIndex = index"
              tabindex="0"
            >
              <div
                class="w-full overflow-hidden rounded-md transition-opacity"
                :class="index === activeIndex ? 'opacity-100' : 'opacity-80'"
                :style="{ height: barHeight(bucket) }"
              >
                <div class="flex h-full w-full flex-col-reverse">
                  <div
                    v-for="level in STACK_ORDER"
                    :key="level"
                    :class="LEVEL_COLOR[level].bar"
                    :style="{ height: segmentHeight(bucket, level) }"
                  />
                </div>
              </div>
              <!-- 空柱占位 -->
              <div
                v-if="bucket.total === 0"
                class="h-0.5 w-full rounded-full bg-black/10"
                aria-hidden="true"
              />
            </div>
          </div>

          <!-- 横轴 -->
          <div class="mt-1.5 flex justify-between gap-1.5">
            <div
              v-for="(bucket, index) in buckets"
              :key="bucket.date"
              class="w-full min-w-0 truncate text-center text-[10px] tabular-nums"
              :style="{ maxWidth: barMaxWidth }"
              :class="index === activeIndex ? 'text-text-hover' : 'text-text-muted/70'"
            >
              {{ bucketLabel(bucket) }}
            </div>
          </div>
        </div>

        <!-- 选中日明细 -->
        <div
          class="flex w-full shrink-0 flex-col gap-2 rounded-xl bg-white/60 p-3 lg:w-52"
          aria-live="polite"
        >
          <p class="text-[11px] text-text-muted">{{ activeDateLabel(activeBucket) }}</p>
          <p class="text-xl font-semibold tabular-nums text-text-hover">
            {{ fmt(activeBucket?.total ?? 0) }}
            <span class="text-xs font-normal text-text-muted">条</span>
          </p>

          <ul v-if="activeBreakdown.length > 0" class="flex flex-col gap-1">
            <li
              v-for="item in activeBreakdown"
              :key="item.level"
              class="flex items-center justify-between text-[11px]"
            >
              <span class="flex items-center gap-1.5 text-text-muted">
                <span class="size-2 rounded-sm" :class="LEVEL_COLOR[item.level].dot" />
                {{ LEVEL_LABEL[item.level] }}
              </span>
              <span class="tabular-nums" :class="LEVEL_COLOR[item.level].text">
                {{ fmt(item.count) }}
              </span>
            </li>
          </ul>
          <p v-else class="text-[11px] text-text-muted/70">该区间无日志</p>

          <div class="mt-auto border-t border-black/5 pt-2 text-[11px] text-text-muted">
            {{ activeUnit }}：{{ activeDays }} / {{ buckets.length }}
          </div>
        </div>
      </div>
    </div>
  </div>
</template>
