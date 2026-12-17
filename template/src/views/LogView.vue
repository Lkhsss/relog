<script setup lang="ts">
import axios from 'axios'
import { computed, nextTick, onBeforeUnmount, onMounted, reactive, ref } from 'vue'
import { ChevronDownIcon, XMarkIcon } from '@heroicons/vue/20/solid'
import type { Log, LogResponse, PageResult } from '@/models/log'

const size = ref(20)
const rows = ref<LogResponse[]>([])
const loading = ref(false)
const error = ref('')
const hasMore = ref(false)
const nextCursor = ref<string | null>(null)
const logScroller = ref<HTMLElement | null>(null)

/** 日志等级，数值越小越严重 */
const LEVELS = ['fatal', 'error', 'warn', 'info', 'debug', 'trace'] as const

/** 抓取全部等级，默认全部启用 */
const ALL_LEVELS: string[] = [...LEVELS]

const filters = reactive({
  level: [...ALL_LEVELS],
  source: '',
  host: '',
  app: '',
  pid: '',
  msg: '',
  remote_ip: '',
  keyword: '',
  start: '',
  end: '',
})

/** 全部等级启用等价于“不限等级” */
const levelAllEnabled = computed(() => filters.level.length === ALL_LEVELS.length)

const hasFilter = computed(
  () =>
    !levelAllEnabled.value ||
    [
      filters.source,
      filters.host,
      filters.app,
      filters.pid,
      filters.msg,
      filters.remote_ip,
      filters.keyword,
    ].some((v) => v.trim() !== '') ||
    filters.start !== '' ||
    filters.end !== '',
)

/** datetime-local 是本地时间，转成 UTC 的 RFC 3339 再发给后端 */
function toIso(value: string): string | undefined {
  if (!value) return undefined
  const date = new Date(value)
  return Number.isNaN(date.getTime()) ? undefined : date.toISOString()
}

function buildParams() {
  const params: Record<string, string | number> = { size: size.value }
  // 全部等级启用时不传 level，交给后端返回全部
  if (!levelAllEnabled.value && filters.level.length > 0) params.level = filters.level.join(',')

  const texts = ['source', 'host', 'app', 'pid', 'msg', 'remote_ip', 'keyword'] as const
  for (const key of texts) {
    const value = filters[key].trim()
    if (value) params[key] = value
  }

  const start = toIso(filters.start)
  if (start) params.start = start
  const end = toIso(filters.end)
  if (end) params.end = end

  return params
}

let requestId = 0

async function fetchLogs(append = false) {
  if (loading.value) return
  if (append && (!hasMore.value || nextCursor.value === null)) return
  const current = ++requestId
  const cursor = append ? nextCursor.value : null
  const scroller = logScroller.value
  const previousHeight = scroller?.scrollHeight ?? 0
  const previousTop = scroller?.scrollTop ?? 0
  loading.value = true
  error.value = ''
  try {
    const params = buildParams()
    params.before_id = cursor ?? '0'
    const { data } = await axios.get<PageResult<LogResponse>>('/api/logs', {
      params,
    })
    // 快速输入时丢弃过期响应
    if (current !== requestId) return
    if (append) {
      rows.value = [...data.data, ...rows.value]
      await nextTick()
      if (scroller) scroller.scrollTop = scroller.scrollHeight - previousHeight + previousTop
    } else {
      rows.value = data.data
      await nextTick()
      if (scroller) scroller.scrollTop = 0
    }
    hasMore.value = data.has_more ?? false
    nextCursor.value = data.next_cursor ?? null
  } catch (e) {
    if (current !== requestId) return
    error.value = e instanceof Error ? e.message : '加载失败'
  } finally {
    if (current === requestId) loading.value = false
  }
}

/** 筛选条件变化后回到第一页并重新查询 */
function reload() {
  requestId++
  loading.value = false
  rows.value = []
  hasMore.value = false
  nextCursor.value = null
  if (logScroller.value) logScroller.value.scrollTop = 0
  void fetchLogs()
}

function onLogScroll() {
  if (logScroller.value && logScroller.value.scrollTop <= 120) void fetchLogs(true)
}

let debounceTimer: ReturnType<typeof setTimeout> | undefined

/** 文本输入防抖 */
function onTextInput() {
  clearTimeout(debounceTimer)
  debounceTimer = setTimeout(reload, 350)
}

function resetFilters() {
  clearTimeout(debounceTimer)
  filters.level = [...ALL_LEVELS]
  filters.source = ''
  filters.host = ''
  filters.app = ''
  filters.pid = ''
  filters.msg = ''
  filters.remote_ip = ''
  filters.keyword = ''
  filters.start = ''
  filters.end = ''
  timeDraft.start = ''
  timeDraft.end = ''
  timeOpen.value = false
  levelOpen.value = false
  reload()
}

const levelOpen = ref(false)
const levelBox = ref<HTMLElement | null>(null)

/* ---------- 时间范围弹窗 ---------- */

const timeOpen = ref(false)
const timeBox = ref<HTMLElement | null>(null)
const timePop = ref<HTMLElement | null>(null)

/** 弹窗宽度（px），用于贴边修正 */
const POP_WIDTH = 288

/** 弹窗采用 fixed 定位并传送到 body，避免被表格滚动容器裁剪 */
const popStyle = ref<Record<string, string>>({})

/** 按钮下方空间不足时向上翻转，并限制最大高度 */
async function placePopover() {
  const anchor = timeBox.value?.querySelector('button')
  if (!anchor) return

  const rect = anchor.getBoundingClientRect()
  const left = Math.max(8, Math.min(rect.left, window.innerWidth - POP_WIDTH - 8))
  const gap = 6
  const below = window.innerHeight - rect.bottom - gap - 8

  popStyle.value = {
    top: `${rect.bottom + gap}px`,
    left: `${left}px`,
    width: `${POP_WIDTH}px`,
    maxHeight: `${Math.max(120, below)}px`,
  }

  await nextTick()

  const height = timePop.value?.offsetHeight ?? 0
  const above = rect.top - gap - 8
  if (height > below && above > below) {
    popStyle.value = {
      top: `${Math.max(8, rect.top - gap - height)}px`,
      left: `${left}px`,
      width: `${POP_WIDTH}px`,
      maxHeight: `${Math.max(120, above)}px`,
    }
  }
}

/** 弹窗中的草稿，点“应用”才生效 */
const timeDraft = reactive({ start: '', end: '' })

const MINUTE = 60 * 1000

/** Date -> datetime-local 需要的本地时间字符串 YYYY-MM-DDTHH:mm */
function toLocalInput(date: Date): string {
  const pad = (n: number) => String(n).padStart(2, '0')
  return `${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())}T${pad(
    date.getHours(),
  )}:${pad(date.getMinutes())}`
}

const TIME_PRESETS = [
  { label: '15 分钟', minutes: 15 },
  { label: '1 小时', minutes: 60 },
  { label: '24 小时', minutes: 60 * 24 },
  { label: '7 天', minutes: 60 * 24 * 7 },
] as const

function toggleLevel() {
  if (!levelOpen.value) timeOpen.value = false
  levelOpen.value = !levelOpen.value
}

/** 点击药丸切换启用状态；至少保留一个等级 */
function toggleLevelItem(level: string) {
  const set = new Set(filters.level)
  if (set.has(level)) {
    if (set.size === 1) return // 至少保留一个，否则无法表达“全部排除”
    set.delete(level)
  } else {
    set.add(level)
  }
  filters.level = LEVELS.filter((item) => set.has(item))
  reload()
}

/** Level 按钮文案 */
const levelLabel = computed(() =>
  levelAllEnabled.value ? '全部' : `${filters.level.length} / ${ALL_LEVELS.length}`,
)

const levelTitle = computed(() =>
  levelAllEnabled.value ? '全部等级' : `已启用：${filters.level.join(', ')}`,
)

async function toggleTime() {
  if (timeOpen.value) {
    timeOpen.value = false
    return
  }
  timeDraft.start = filters.start
  timeDraft.end = filters.end
  levelOpen.value = false
  timeOpen.value = true
  await placePopover()
}

function applyPreset(minutes: number) {
  const now = new Date()
  timeDraft.start = toLocalInput(new Date(now.getTime() - minutes * MINUTE))
  timeDraft.end = toLocalInput(now)
}

/** 今天 00:00 至今 */
function applyToday() {
  const now = new Date()
  const midnight = new Date(now.getFullYear(), now.getMonth(), now.getDate())
  timeDraft.start = toLocalInput(midnight)
  timeDraft.end = toLocalInput(now)
}

function applyTime() {
  filters.start = timeDraft.start
  filters.end = timeDraft.end
  timeOpen.value = false
  reload()
}

function clearTime() {
  timeDraft.start = ''
  timeDraft.end = ''
  filters.start = ''
  filters.end = ''
  timeOpen.value = false
  reload()
}

/** 时间筛选按钮上的摘要文案 */
const timeLabel = computed(() => {
  const fmt = (v: string) => (v ? v.slice(5).replace('T', ' ') : '')
  const { start, end } = filters
  if (start && end) {
    return start.slice(0, 10) === end.slice(0, 10)
      ? `${fmt(start)} ~ ${fmt(end).slice(6)}`
      : `${fmt(start)} ~ ${fmt(end)}`
  }
  if (start) return `≥ ${fmt(start)}`
  if (end) return `≤ ${fmt(end)}`
  return '全部时间'
})

const timeTitle = computed(() => {
  const fmt = (v: string) => (v ? v.replace('T', ' ') : '')
  if (!filters.start && !filters.end) return '未设置时间范围'
  return `起：${fmt(filters.start) || '不限'}　止：${fmt(filters.end) || '不限'}（本地时间）`
})

function onDocumentClick(event: MouseEvent) {
  const target = event.target as Node
  if (levelOpen.value && levelBox.value && !levelBox.value.contains(target)) {
    levelOpen.value = false
  }
  if (timeOpen.value && !timePop.value?.contains(target) && !timeBox.value?.contains(target)) {
    timeOpen.value = false
  }
}

/** 页面滚动或窗口缩放时锚点位置会失效，直接收起（弹窗内部滚动除外） */
function onViewportChange(event: Event) {
  if (!timeOpen.value) return
  const target = event.target
  if (target instanceof Node && timePop.value?.contains(target)) return
  timeOpen.value = false
}

onMounted(() => {
  document.addEventListener('click', onDocumentClick)
  window.addEventListener('scroll', onViewportChange, true)
  window.addEventListener('resize', onViewportChange)
  void fetchLogs()
})

onBeforeUnmount(() => {
  document.removeEventListener('click', onDocumentClick)
  window.removeEventListener('scroll', onViewportChange, true)
  window.removeEventListener('resize', onViewportChange)
  clearTimeout(debounceTimer)
})

/** 时间列固定展示服务端入库时间 */
function rowTime(row: LogResponse): string | null {
  return row.ingest_time ?? null
}

function fmtText(value: unknown): string {
  if (value === null || value === undefined || value === '') return '-'
  return String(value)
}

/** 统一显示为 UTC 的 ISO 形式，如 2026-12-07T12:34:56Z */
function fmtTime(value: unknown): string {
  if (!value) return '-'
  const date = value instanceof Date ? value : new Date(String(value))
  if (Number.isNaN(date.getTime())) return String(value)
  const pad = (n: number) => String(n).padStart(2, '0')
  return `${date.getUTCFullYear()}-${pad(date.getUTCMonth() + 1)}-${pad(date.getUTCDate())}T${pad(
    date.getUTCHours(),
  )}:${pad(date.getUTCMinutes())}:${pad(date.getUTCSeconds())}Z`
}

/** 悬浮提示显示本地时间，便于对照 */
function fmtFullTime(value: unknown): string {
  if (!value) return ''
  const date = value instanceof Date ? value : new Date(String(value))
  if (Number.isNaN(date.getTime())) return String(value)
  const pad = (n: number) => String(n).padStart(2, '0')
  return `${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())} ${pad(
    date.getHours(),
  )}:${pad(date.getMinutes())}:${pad(date.getSeconds())} 本地时间`
}

// 获取本地时区，带时区
function toLocalISOString(value: unknown): string {
  if (!value) return ''
  const date = value instanceof Date ? value : new Date(String(value))
  const pad = (n: number, len = 2) => String(Math.abs(n)).padStart(len, '0')

  const year = date.getFullYear()
  const month = pad(date.getMonth() + 1)
  const day = pad(date.getDate())
  const hour = pad(date.getHours())
  const minute = pad(date.getMinutes())
  const second = pad(date.getSeconds())

  // getTimezoneOffset() 返回「本地与 UTC 的分钟差」，且符号相反：
  // 东八区返回 -480，需要取反
  const offsetMin = -date.getTimezoneOffset()
  const sign = offsetMin >= 0 ? '+' : '-'
  const offsetHour = pad(Math.floor(Math.abs(offsetMin) / 60))
  const offsetMinute = pad(Math.abs(offsetMin) % 60)

  return `${year}-${month}-${day}T${hour}:${minute}:${second}${sign}${offsetHour}:${offsetMinute}`
}

function fmtFields(fields: Log['fields']): string {
  if (!fields) return '-'
  try {
    return JSON.stringify(fields)
  } catch {
    return String(fields)
  }
}

function levelClass(level: string | null | undefined): string {
  switch ((level ?? '').toLowerCase()) {
    case 'fatal':
      return 'bg-rose-600/15 text-rose-700 ring-rose-600/25'
    case 'error':
      return 'bg-rose-500/15 text-rose-600 ring-rose-500/25'
    case 'warn':
    case 'warning':
      return 'bg-amber-500/15 text-amber-700 ring-amber-500/25'
    case 'info':
      return 'bg-emerald-500/15 text-emerald-700 ring-emerald-500/25'
    case 'debug':
      return 'bg-sky-500/15 text-sky-700 ring-sky-500/25'
    case 'trace':
      return 'bg-slate-500/15 text-slate-600 ring-slate-500/20'
    default:
      return 'bg-slate-400/15 text-text-muted ring-slate-400/20'
  }
}

const TH = 'px-3 py-2.5 text-left text-xs font-medium uppercase tracking-wide text-text-muted'
const TD = 'px-3 py-2'

const FILTER_CELL = 'px-2 py-1.5 align-top font-normal normal-case tracking-normal'
const INPUT =
  'w-full rounded-md border border-black/10 bg-white/70 px-1.5 py-1 text-xs text-text-hover outline-none transition placeholder:text-text-muted/60 focus:border-primary-100/60 focus:bg-white focus:ring-2 focus:ring-primary-100/25'
/** 弹窗内的小按钮 */
const POP_BTN =
  'rounded-md px-2 py-1 text-xs transition-colors disabled:opacity-40 disabled:pointer-events-none'
const POP_PRESET =
  'rounded-md bg-black/5 px-1.5 py-1 text-[11px] text-text-muted transition-colors hover:bg-primary-100/20 hover:text-text-hover'
</script>

<template>
  <div class="flex h-full min-h-0 flex-col gap-4">
    <div
      ref="logScroller"
      class="min-h-0 flex-1 overflow-auto rounded-xl border border-white/50 bg-white/40"
      @scroll.passive="onLogScroll"
    >
      <table class="w-full min-w-348 table-fixed border-collapse text-sm">
        <thead class="sticky top-0 z-10 rounded-t-xl bg-white/85 backdrop-blur">
          <tr class="select-none">
            <th scope="col" :class="[TH, 'w-12']">ID</th>
            <th :class="[TH, 'w-46 whitespace-nowrap']">Time</th>
            <th :class="[TH, 'w-18']">Level</th>
            <th :class="[TH, 'w-28']">Source</th>
            <th :class="[TH, 'w-32']">Host</th>
            <th :class="[TH, 'w-28']">App</th>
            <th :class="[TH, 'w-18']">PID</th>
            <th :class="[TH, 'w-22']">Remote IP</th>
            <th :class="TH">Message</th>
            <th :class="[TH, 'w-72']">Fields</th>
          </tr>

          <tr class="border-t border-black/5">
            <td></td>
            <!-- Time：点击弹出时间范围面板 -->
            <th :class="[FILTER_CELL, 'w-44']">
              <div ref="timeBox" class="relative">
                <button
                  type="button"
                  class="flex w-full items-center justify-between gap-1 rounded-md border px-1.5 py-1 text-xs outline-none transition hover:bg-white focus:ring-2 focus:ring-primary-100/25"
                  :class="
                    filters.start || filters.end
                      ? 'border-primary-100/50 bg-primary-100/10 text-text-hover'
                      : 'border-black/10 bg-white/70 text-text-muted'
                  "
                  :title="timeTitle"
                  aria-haspopup="dialog"
                  :aria-expanded="timeOpen"
                  @click.stop="toggleTime"
                >
                  <span class="truncate">{{ timeLabel }}</span>
                  <ChevronDownIcon class="size-3 shrink-0 opacity-70" />
                </button>

                <Teleport to="body">
                  <div
                    v-if="timeOpen"
                    ref="timePop"
                    role="dialog"
                    aria-label="时间范围"
                    class="fixed z-50 overflow-y-auto rounded-xl border border-black/10 bg-white p-2.5 shadow-xl shadow-black/15"
                    :style="popStyle"
                  >
                    <p class="mb-1.5 text-[11px] font-medium text-text-muted">快捷范围</p>
                    <div class="mb-2 flex flex-wrap gap-1">
                      <button
                        v-for="preset in TIME_PRESETS"
                        :key="preset.label"
                        type="button"
                        :class="POP_PRESET"
                        @click="applyPreset(preset.minutes)"
                      >
                        {{ preset.label }}
                      </button>
                      <button type="button" :class="POP_PRESET" @click="applyToday">今天</button>
                    </div>

                    <label class="mb-1.5 flex flex-col gap-1">
                      <span class="text-[11px] text-text-muted">起始时间</span>
                      <input
                        v-model="timeDraft.start"
                        type="datetime-local"
                        :class="[INPUT, 'text-[11px]']"
                      />
                    </label>

                    <label class="flex flex-col gap-1">
                      <span class="text-[11px] text-text-muted">结束时间</span>
                      <input
                        v-model="timeDraft.end"
                        type="datetime-local"
                        :class="[INPUT, 'text-[11px]']"
                      />
                    </label>

                    <!-- <p class="mt-1.5 text-[10px] text-text-muted/70">
                      按本地时间选择，查询时转换为 UTC
                    </p> -->

                    <div class="mt-2 flex items-center justify-between gap-1">
                      <button
                        type="button"
                        :class="[POP_BTN, 'text-text-muted hover:bg-black/5 hover:text-text-hover']"
                        @click="clearTime"
                      >
                        清空
                      </button>
                      <button
                        type="button"
                        :class="[
                          POP_BTN,
                          'bg-primary-100/20 font-medium text-text-hover hover:bg-primary-100/30',
                        ]"
                        @click="applyTime"
                      >
                        应用
                      </button>
                    </div>
                  </div>
                </Teleport>
              </div>
            </th>

            <!-- Level：多选下拉 -->
            <th :class="[FILTER_CELL, 'w-20']">
              <div ref="levelBox" class="relative">
                <button
                  type="button"
                  class="flex w-full items-center justify-between gap-1 rounded-md border border-black/10 bg-white/70 px-1.5 py-1 text-xs text-text-hover outline-none transition hover:bg-white focus:border-primary-100/60 focus:ring-2 focus:ring-primary-100/25"
                  :class="
                    levelAllEnabled
                      ? 'text-text-muted'
                      : 'border-primary-100/50 bg-primary-100/10 text-text-hover'
                  "
                  :title="levelTitle"
                  aria-haspopup="true"
                  :aria-expanded="levelOpen"
                  @click.stop="toggleLevel"
                >
                  <span class="truncate">{{ levelLabel }}</span>
                  <ChevronDownIcon class="size-3 shrink-0 opacity-70" />
                </button>

                <div
                  v-if="levelOpen"
                  class="absolute top-full left-0 z-30 mt-1 w-full rounded-xl border border-black/10 bg-white p-1 shadow-xl shadow-black/10"
                >
                  <div class="flex flex-col gap-1">
                    <button
                      v-for="level in LEVELS"
                      :key="level"
                      type="button"
                      class="w-full rounded-md px-1.5 py-0.5 text-center text-xs font-medium ring-1 ring-inset transition"
                      :class="
                        filters.level.includes(level)
                          ? levelClass(level)
                          : 'bg-black/5 text-text-muted/60 line-through ring-transparent hover:bg-black/10'
                      "
                      :aria-pressed="filters.level.includes(level)"
                      :title="
                        filters.level.includes(level) ? `点击排除 ${level}` : `点击包含 ${level}`
                      "
                      @click="toggleLevelItem(level)"
                    >
                      {{ level }}
                    </button>
                  </div>
                </div>
              </div>
            </th>

            <th :class="[FILTER_CELL, 'w-28']">
              <input
                v-model="filters.source"
                :class="INPUT"
                placeholder="包含…"
                aria-label="来源包含"
                @input="onTextInput"
              />
            </th>
            <th :class="[FILTER_CELL, 'w-32']">
              <input
                v-model="filters.host"
                :class="INPUT"
                placeholder="包含…"
                aria-label="主机包含"
                @input="onTextInput"
              />
            </th>
            <th :class="[FILTER_CELL, 'w-28']">
              <input
                v-model="filters.app"
                :class="INPUT"
                placeholder="包含…"
                aria-label="应用包含"
                @input="onTextInput"
              />
            </th>
            <th :class="[FILTER_CELL, 'w-16']">
              <input
                v-model="filters.pid"
                :class="INPUT"
                placeholder="包含…"
                aria-label="进程号包含"
                @input="onTextInput"
              />
            </th>
            <th :class="[FILTER_CELL, 'w-32']">
              <input
                v-model="filters.remote_ip"
                :class="INPUT"
                placeholder="包含…"
                aria-label="来源 IP 包含"
                @input="onTextInput"
              />
            </th>
            <th :class="FILTER_CELL">
              <input
                v-model="filters.msg"
                :class="INPUT"
                placeholder="消息包含…"
                aria-label="消息包含"
                @input="onTextInput"
              />
            </th>
            <th :class="[FILTER_CELL, 'w-72']">
              <div class="flex items-center gap-1">
                <input
                  v-model="filters.keyword"
                  :class="INPUT"
                  placeholder="全文关键字（含 fields）"
                  aria-label="全文关键字"
                  title="同时搜索来源、主机名、应用、进程号、消息、结构化字段、发送端时间与来源 IP"
                  @input="onTextInput"
                />
                <button
                  type="button"
                  class="flex size-6 shrink-0 items-center justify-center rounded-md text-text-muted transition-colors hover:bg-black/5 hover:text-text-hover disabled:opacity-30 disabled:hover:bg-transparent"
                  :disabled="!hasFilter"
                  aria-label="清空筛选"
                  title="清空筛选"
                  @click="resetFilters"
                >
                  <XMarkIcon class="size-3.5" />
                </button>
              </div>
            </th>
          </tr>
        </thead>

        <tbody>
          <tr v-if="error">
            <td colspan="10" class="px-3 py-8 text-center text-sm text-rose-600">
              加载失败：{{ error }} <button class="underline" @click="fetchLogs(rows.length > 0)">重试</button>
            </td>
          </tr>
          <tr v-else-if="loading && rows.length === 0">
            <td colspan="10" class="px-3 py-16 text-center text-sm text-text-muted">加载中…</td>
          </tr>
          <tr v-else-if="rows.length === 0">
            <td colspan="10" class="px-3 py-16 text-center text-sm text-text-muted">暂无数据</td>
          </tr>
          <tr v-if="loading && rows.length > 0">
            <td colspan="10" class="px-3 py-3 text-center text-xs text-text-muted">加载更早日志…</td>
          </tr>

          <tr
            v-for="row in rows"
            :key="row.id"
            class="border-t border-black/5 align-top transition-colors hover:bg-black/3"
          >
            <td :class="[TD, 'truncate font-mono text-xs text-text-muted']" :title="String(row.id)">
              {{ row.id }}
            </td>
            <td :class="[TD, 'whitespace-nowrap font-mono text-xs text-text-muted']">
              <span>{{ toLocalISOString(rowTime(row)) }}</span>
            </td>

            <td :class="TD">
              <span
                class="inline-flex items-center rounded-md px-1.5 py-0.5 text-xs font-medium ring-1 ring-inset select-none"
                :class="levelClass(row.log.level)"
              >
                {{ fmtText(row.log.level) }}
              </span>
            </td>

            <td :class="[TD, 'truncate text-text-muted']" :title="fmtText(row.log.source)">
              {{ fmtText(row.log.source) }}
            </td>
            <td :class="[TD, 'truncate text-text-muted']" :title="fmtText(row.log.host)">
              {{ fmtText(row.log.host) }}
            </td>
            <td :class="[TD, 'truncate text-text-hover']">{{ fmtText(row.log.app) }}</td>
            <td :class="[TD, 'truncate text-xs tabular-nums text-text-muted']">
              {{ fmtText(row.log.pid) }}
            </td>

            <td :class="[TD, 'truncate font-mono text-xs text-text-muted']">
              {{ fmtText(row.remote_ip) }}
            </td>

            <td :class="[TD, 'truncate text-text-hover']" :title="fmtText(row.log.msg)">
              {{ fmtText(row.log.msg) }}
            </td>

            <td :class="TD">
              <span
                class="block truncate font-mono text-xs text-text-muted"
                :title="fmtFields(row.log.fields)"
              >
                {{ fmtFields(row.log.fields) }}
              </span>
            </td>
          </tr>
        </tbody>
      </table>
    </div>

    <div class="shrink-0 text-center text-xs text-text-muted" aria-live="polite">
      {{ loading ? '正在加载…' : hasMore ? '向上滚动加载更早日志' : rows.length ? '已加载全部日志' : '' }}
    </div>
  </div>
</template>
