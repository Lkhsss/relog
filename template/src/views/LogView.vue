<script setup lang="ts">
import axios from 'axios'
import { computed, nextTick, onBeforeUnmount, onMounted, reactive, ref } from 'vue'
import { ChevronDownIcon, XMarkIcon } from '@heroicons/vue/20/solid'
import type { Log, LogResponse, PageResult } from '@/models/log'
import LogSkeletonRow from '@/components/LogSkeletonRow.vue'

const MIN_PAGE_SIZE = 20
const MAX_PAGE_SIZE = 500
const ESTIMATED_ROW_HEIGHT = 36
const PAGE_OVERSCAN = 10
const NEAR_BOTTOM_THRESHOLD = 160
const MAX_AUTO_FILL_ROUNDS = 30
const APPEND_SKELETON_ROWS = 5
const SCROLL_LOAD_DEBOUNCE = 180

const size = ref(MIN_PAGE_SIZE)
const rows = ref<LogResponse[]>([])
const loading = ref(false)
const error = ref('')
const hasMore = ref(false)
const nextCursor = ref<string | null>(null)
const total = ref(0)
const globalScrollBase = ref(0)
const skeletonPending = ref(false)
const jumpSkeleton = ref(false)
const logScroller = ref<HTMLElement | null>(null)
const horizontalScroller = ref<HTMLElement | null>(null)
const logTable = ref<HTMLElement | null>(null)
const scrollbarTrack = ref<HTMLElement | null>(null)
const scrollbarThumb = ref<HTMLElement | null>(null)

const SCROLLBAR_INSET = 4
const MIN_THUMB_HEIGHT = 24

const scrollbarVisible = ref(false)
const scrollbarHovered = ref(false)
const scrollbarActive = ref(false)
const scrollbarDragging = ref(false)
const jumpDragging = ref(false)
let jumpTargetProgress = 0
const thumbHeight = ref(0)
const thumbTop = ref(0)
const scrollbarTop = ref(SCROLLBAR_INSET)
const horizontalScrollbarHeight = ref(0)

const scrollbarTrackStyle = computed(() => ({
  top: `${scrollbarTop.value}px`,
  right: `${SCROLLBAR_INSET}px`,
  bottom: `${horizontalScrollbarHeight.value + SCROLLBAR_INSET}px`,
}))

const scrollbarThumbStyle = computed(() => ({
  height: `${thumbHeight.value}px`,
  transform: `translateY(${thumbTop.value}px)`,
}))

const jumpSkeletonRows = computed(() =>
  Math.min(
    30,
    Math.max(8, Math.ceil((logScroller.value?.clientHeight ?? 600) / ESTIMATED_ROW_HEIGHT)),
  ),
)

/** 按视口高度估算首批条数，确保初始列表能覆盖可视区域 */
function computePageSize(): number {
  const height = logScroller.value?.clientHeight ?? window.innerHeight
  const estimated = Math.ceil(height / ESTIMATED_ROW_HEIGHT) + PAGE_OVERSCAN
  return Math.min(MAX_PAGE_SIZE, Math.max(MIN_PAGE_SIZE, estimated))
}

function isNearBottom(element: HTMLElement): boolean {
  const skeletonHeight = skeletonPending.value
    ? APPEND_SKELETON_ROWS * ESTIMATED_ROW_HEIGHT
    : 0
  return element.scrollHeight - skeletonHeight - element.scrollTop - element.clientHeight <= NEAR_BOTTOM_THRESHOLD
}

let scrollbarHideTimer: ReturnType<typeof setTimeout> | undefined
let scrollbarDragY = 0
let jumpDragOriginProgress = 0
let jumpDragMaxThumbTop = 1
let measuredRowHeight = ESTIMATED_ROW_HEIGHT
const JUMP_LOAD_DEBOUNCE = 120
let jumpLoadTimer: ReturnType<typeof setTimeout> | undefined
let jumpLoadController: AbortController | null = null

function updateHorizontalScrollbarHeight() {
  const element = horizontalScroller.value
  horizontalScrollbarHeight.value = element
    ? Math.max(0, element.offsetHeight - element.clientHeight)
    : 0
}

function getScrollbarMetrics(element: HTMLElement) {
  const totalCount = Math.max(total.value, rows.value.length)
  if (totalCount <= 0) return null

  const header = logTable.value?.querySelector('thead')
  const headerHeight = header?.getBoundingClientRect().height ?? 0
  const topOffset = headerHeight + SCROLLBAR_INSET * 2
  scrollbarTop.value = topOffset

  const viewportHeight = horizontalScroller.value?.clientHeight ?? element.clientHeight
  const trackHeight = Math.max(0, viewportHeight - topOffset - SCROLLBAR_INSET)
  if (trackHeight <= 0) return null

  const bodyHeight = Math.max(0, element.scrollHeight - headerHeight)
  const rowHeight =
    rows.value.length > 0 && bodyHeight > 0
      ? bodyHeight / rows.value.length
      : measuredRowHeight
  if (
    rows.value.length > 0 &&
    bodyHeight > 0 &&
    !jumpSkeleton.value &&
    !skeletonPending.value
  ) {
    measuredRowHeight = Math.min(120, Math.max(20, rowHeight))
  }
  const totalContentHeight = Math.max(element.scrollHeight, headerHeight + rowHeight * totalCount)
  const height = Math.min(
    trackHeight,
    Math.max(MIN_THUMB_HEIGHT, Math.round((trackHeight * element.clientHeight) / totalContentHeight)),
  )
  const maxThumbTop = Math.max(0, trackHeight - height)
  const totalScrollable = Math.max(0, totalContentHeight - element.clientHeight)

  return { trackHeight, height, maxThumbTop, totalScrollable }
}

function updateCustomScrollbar() {
  const element = logScroller.value
  if (!element) {
    scrollbarVisible.value = false
    return
  }

  const metrics = getScrollbarMetrics(element)
  if (!metrics || metrics.totalScrollable <= 1) {
    scrollbarVisible.value = false
    thumbHeight.value = 0
    thumbTop.value = 0
    return
  }

  const progress =
    jumpDragging.value || jumpSkeleton.value
      ? jumpTargetProgress
      : Math.min(
          1,
          Math.max(0, (globalScrollBase.value + element.scrollTop) / metrics.totalScrollable),
        )
  thumbHeight.value = metrics.height
  thumbTop.value = Math.round(progress * metrics.maxThumbTop)
  scrollbarVisible.value = true
}

function flashScrollbar() {
  scrollbarActive.value = true
  clearTimeout(scrollbarHideTimer)
  scrollbarHideTimer = setTimeout(() => {
    scrollbarActive.value = false
  }, 900)
}

function cancelJumpLoad() {
  clearTimeout(jumpLoadTimer)
  jumpLoadTimer = undefined
  if (jumpLoadController) {
    jumpLoadController.abort()
    jumpLoadController = null
  }
  jumpDragging.value = false
  jumpSkeleton.value = false
}

function scheduleJumpLoad(immediate = false) {
  clearTimeout(jumpLoadTimer)
  if (immediate) {
    jumpLoadTimer = undefined
    void loadPageAtProgress()
    return
  }
  jumpLoadTimer = setTimeout(() => {
    jumpLoadTimer = undefined
    void loadPageAtProgress()
  }, JUMP_LOAD_DEBOUNCE)
}

function setJumpProgress(progress: number, maxThumbTop?: number) {
  jumpTargetProgress = Math.min(1, Math.max(0, progress))
  cancelPendingScrollLoad()
  if (jumpLoadController) {
    jumpLoadController.abort()
    jumpLoadController = null
  }
  if (!jumpSkeleton.value) {
    jumpSkeleton.value = true
    rows.value = []
    globalScrollBase.value = 0
    if (logScroller.value) logScroller.value.scrollTop = 0
  }
  if (maxThumbTop !== undefined) {
    thumbTop.value = Math.round(jumpTargetProgress * Math.max(0, maxThumbTop))
    scrollbarVisible.value = true
  } else {
    void nextTick(updateCustomScrollbar)
  }
  scheduleJumpLoad()
  flashScrollbar()
}

async function loadPageAtProgress() {
  const element = logScroller.value
  const metrics = element ? getScrollbarMetrics(element) : null
  const totalCount = Math.max(total.value, rows.value.length)
  if (!element || !metrics || totalCount <= 0) {
    jumpSkeleton.value = false
    return
  }

  clearTimeout(jumpLoadTimer)
  jumpLoadTimer = undefined
  if (jumpLoadController) jumpLoadController.abort()
  const controller = new AbortController()
  jumpLoadController = controller
  const current = ++requestId
  const progress = Math.min(1, Math.max(0, jumpTargetProgress))
  const targetScroll = progress * metrics.totalScrollable
  const rowHeight = measuredRowHeight
  const pageSize = Math.max(MIN_PAGE_SIZE, Math.min(size.value, MAX_PAGE_SIZE))
  const maxOffset = Math.max(0, totalCount - pageSize)
  const offset = Math.min(Math.max(0, Math.floor(targetScroll / rowHeight)), maxOffset)
  const page = Math.floor(offset / pageSize) + 1
  const pageStartOffset = (page - 1) * pageSize
  const localOffset = Math.max(0, targetScroll - pageStartOffset * rowHeight)
  const params = buildParams()
  params.size = pageSize
  params.page = page
  error.value = ''

  try {
    const { data } = await axios.get<PageResult<LogResponse>>('/api/logs', {
      params,
      signal: controller.signal,
    })
    if (current !== requestId || controller.signal.aborted) return
    if (jumpLoadController === controller) jumpLoadController = null
    rows.value = data.data
    total.value = data.total ?? totalCount
    globalScrollBase.value = pageStartOffset * rowHeight
    hasMore.value = pageStartOffset + data.data.length < total.value
    const lastRow = data.data[data.data.length - 1]
    nextCursor.value = lastRow ? String(lastRow.id) : null
    jumpSkeleton.value = false
    await nextTick()
    element.scrollTop = localOffset
    updateHorizontalScrollbarHeight()
    await nextTick()
    updateCustomScrollbar()
  } catch (e) {
    if (jumpLoadController === controller) jumpLoadController = null
    if (current !== requestId) return
    if (axios.isCancel(e) || (e as { code?: string })?.code === 'ERR_CANCELED') return
    jumpSkeleton.value = false
    error.value = e instanceof Error ? e.message : '加载失败'
  } finally {
    if (jumpLoadController === controller) jumpLoadController = null
  }
}

function onThumbPointerDown(event: PointerEvent) {
  if (!scrollbarThumb.value) return
  const element = logScroller.value
  const metrics = element ? getScrollbarMetrics(element) : null
  if (!metrics) return
  scrollbarDragging.value = true
  jumpDragging.value = true
  scrollbarDragY = event.clientY
  jumpDragMaxThumbTop = Math.max(1, metrics.maxThumbTop)
  jumpDragOriginProgress =
    metrics.maxThumbTop > 0 ? thumbTop.value / metrics.maxThumbTop : jumpTargetProgress
  scrollbarThumb.value.setPointerCapture(event.pointerId)
  setJumpProgress(jumpDragOriginProgress, jumpDragMaxThumbTop)
}

function onThumbPointerMove(event: PointerEvent) {
  if (!scrollbarDragging.value) return
  const delta = event.clientY - scrollbarDragY
  setJumpProgress(
    jumpDragOriginProgress + delta / jumpDragMaxThumbTop,
    jumpDragMaxThumbTop,
  )
}

function onThumbPointerUp(event: PointerEvent) {
  scrollbarDragging.value = false
  jumpDragging.value = false
  if (scrollbarThumb.value?.hasPointerCapture(event.pointerId)) {
    scrollbarThumb.value.releasePointerCapture(event.pointerId)
  }
  if (jumpSkeleton.value && jumpLoadTimer !== undefined) scheduleJumpLoad(true)
  updateCustomScrollbar()
  flashScrollbar()
}

function onTrackClick(event: MouseEvent) {
  const track = scrollbarTrack.value
  if (!track) return
  const rect = track.getBoundingClientRect()
  const maxThumbTop = Math.max(1, rect.height - thumbHeight.value)
  const targetTop = event.clientY - rect.top - thumbHeight.value / 2
  setJumpProgress(targetTop / maxThumbTop)
}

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
let loadGeneration = 0
let pendingViewportFill = false
let scrollLoadTimer: ReturnType<typeof setTimeout> | undefined
let appendController: AbortController | null = null

function cancelPendingScrollLoad(abortInFlight = true) {
  clearTimeout(scrollLoadTimer)
  scrollLoadTimer = undefined
  skeletonPending.value = false
  if (abortInFlight && appendController) {
    appendController.abort()
    appendController = null
  }
}

async function fetchLogs(append = false): Promise<number> {
  if (loading.value) return 0
  if (append && (!hasMore.value || nextCursor.value === null)) return 0
  const current = ++requestId
  const cursor = append ? nextCursor.value : null
  const scroller = logScroller.value
  const previousTop = scroller?.scrollTop ?? 0
  const controller = append ? new AbortController() : null
  if (controller) appendController = controller
  loading.value = true
  error.value = ''
  try {
    const params = buildParams()
    const filterParams = { ...params }
    delete filterParams.size
    params.before_id = cursor ?? '0'
    const [logsResponse, countResponse] = await Promise.all([
      axios.get<PageResult<LogResponse>>('/api/logs', {
        params,
        signal: controller?.signal,
      }),
      append ? Promise.resolve(null) : axios.get<number>('/api/count', { params: filterParams }),
    ])
    const { data } = logsResponse
    if (append && appendController === controller) appendController = null
    // 快速输入时丢弃过期响应
    if (current !== requestId) return 0
    if (append) {
      rows.value = [...rows.value, ...data.data]
      await nextTick()
      if (scroller) scroller.scrollTop = previousTop
    } else {
      rows.value = data.data
      globalScrollBase.value = 0
      await nextTick()
      if (scroller) scroller.scrollTop = 0
    }
    updateHorizontalScrollbarHeight()
    total.value = countResponse?.data ?? data.total ?? rows.value.length
    await nextTick()
    updateCustomScrollbar()
    hasMore.value = data.has_more ?? false
    nextCursor.value = data.next_cursor ?? null
    return data.data.length
  } catch (e) {
    if (append && appendController === controller) appendController = null
    if (current !== requestId) return 0
    if (axios.isCancel(e) || (e as { code?: string })?.code === 'ERR_CANCELED') return 0
    error.value = e instanceof Error ? e.message : '加载失败'
    return 0
  } finally {
    if (append && appendController === controller) appendController = null
    if (current === requestId) {
      loading.value = false
      if (pendingViewportFill) {
        pendingViewportFill = false
        if (!skeletonPending.value) void fillViewport(loadGeneration)
      }
    }
  }
}

/** 内容不足或处于底部时自动继续加载，避免大屏初始列表无法触发滚动 */
async function fillViewport(generation: number, forScroll = false) {
  for (let round = 0; round < MAX_AUTO_FILL_ROUNDS; round++) {
    if (generation !== loadGeneration) return
    if (loading.value || error.value || !hasMore.value || nextCursor.value === null) return
    const element = logScroller.value
    if (!element) return

    const skeletonHeight = skeletonPending.value
      ? APPEND_SKELETON_ROWS * ESTIMATED_ROW_HEIGHT
      : 0
    const underfilled =
      element.scrollHeight - skeletonHeight <= element.clientHeight + NEAR_BOTTOM_THRESHOLD
    if (!underfilled && !isNearBottom(element)) return
    if (!forScroll && skeletonPending.value) return

    const beforeCount = rows.value.length
    const loaded = await fetchLogs(true)
    if (generation !== loadGeneration || loaded === 0 || rows.value.length === beforeCount) return
  }
}

async function runScrollLoad() {
  const generation = loadGeneration
  const element = logScroller.value
  if (!element || generation !== loadGeneration) {
    skeletonPending.value = false
    return
  }
  if (!hasMore.value || nextCursor.value === null || !isNearBottom(element)) {
    cancelPendingScrollLoad()
    return
  }
  if (loading.value) {
    scrollLoadTimer = setTimeout(() => {
      scrollLoadTimer = undefined
      void runScrollLoad()
    }, 50)
    return
  }

  skeletonPending.value = true
  try {
    await fillViewport(generation, true)
  } finally {
    if (generation === loadGeneration) skeletonPending.value = false
  }
}

function scheduleScrollLoad() {
  const element = logScroller.value
  if (!element) return
  if (jumpSkeleton.value) return
  if (!isNearBottom(element)) {
    cancelPendingScrollLoad()
    return
  }
  if (!hasMore.value || nextCursor.value === null) {
    skeletonPending.value = false
    return
  }

  skeletonPending.value = true
  clearTimeout(scrollLoadTimer)
  scrollLoadTimer = setTimeout(() => {
    scrollLoadTimer = undefined
    void runScrollLoad()
  }, SCROLL_LOAD_DEBOUNCE)
}

async function loadFirstPage() {
  cancelPendingScrollLoad()
  cancelJumpLoad()
  const generation = ++loadGeneration
  requestId++
  loading.value = false
  rows.value = []
  hasMore.value = false
  nextCursor.value = null
  total.value = 0
  globalScrollBase.value = 0
  error.value = ''
  skeletonPending.value = false
  scrollbarVisible.value = false
  size.value = computePageSize()
  if (logScroller.value) logScroller.value.scrollTop = 0
  await fetchLogs(false)
  if (generation !== loadGeneration) return
  await fillViewport(generation)
}

/** 筛选条件变化后回到第一页并重新查询 */
function reload() {
  void loadFirstPage()
}

function onLogScroll() {
  const element = logScroller.value
  if (!element) return
  updateCustomScrollbar()
  flashScrollbar()
  if (!jumpSkeleton.value) scheduleScrollLoad()
}

function retryLoad() {
  if (rows.value.length > 0) {
    skeletonPending.value = true
    void fetchLogs(true).finally(() => {
      skeletonPending.value = false
    })
  } else {
    void loadFirstPage()
  }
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

let logResizeObserver: ResizeObserver | undefined

onMounted(() => {
  document.addEventListener('click', onDocumentClick)
  window.addEventListener('scroll', onViewportChange, true)
  window.addEventListener('resize', onViewportChange)
  logResizeObserver = new ResizeObserver(() => {
    updateHorizontalScrollbarHeight()
    updateCustomScrollbar()
    if (loading.value) {
      if (rows.value.length > 0) pendingViewportFill = true
      return
    }
    if (jumpSkeleton.value || skeletonPending.value || scrollLoadTimer !== undefined) return
    void fillViewport(loadGeneration)
  })
  if (logScroller.value) logResizeObserver.observe(logScroller.value)
  if (horizontalScroller.value) logResizeObserver.observe(horizontalScroller.value)
  if (logTable.value) logResizeObserver.observe(logTable.value)
  void loadFirstPage()
  void nextTick(updateCustomScrollbar)
})

onBeforeUnmount(() => {
  cancelPendingScrollLoad()
  cancelJumpLoad()
  logResizeObserver?.disconnect()
  clearTimeout(scrollbarHideTimer)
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

<style scoped>
.log-scroller {
  scrollbar-width: none;
  -ms-overflow-style: none;
}

.log-scroller::-webkit-scrollbar {
  display: none;
}
</style>

<template>
  <div class="flex h-full min-h-0 flex-col gap-4">
    <div
      class="relative min-h-0 flex-1 overflow-hidden rounded-xl border border-white/50 bg-white/40"
      @pointerenter="scrollbarHovered = true"
      @pointerleave="scrollbarHovered = false"
    >
      <div ref="horizontalScroller" class="h-full overflow-x-auto overflow-y-hidden">
        <div
          ref="logScroller"
          class="log-scroller h-full w-full min-w-348 overflow-x-hidden overflow-y-auto"
          @scroll.passive="onLogScroll"
        >
      <table ref="logTable" class="w-full min-w-348 table-fixed border-collapse text-sm">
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
              加载失败：{{ error }} <button class="underline" @click="retryLoad">重试</button>
            </td>
          </tr>
          <template v-else-if="jumpSkeleton">
            <LogSkeletonRow v-for="n in jumpSkeletonRows" :key="`jump-skeleton-${n}`" />
          </template>
          <template v-else-if="loading && rows.length === 0">
            <LogSkeletonRow v-for="n in 8" :key="`initial-skeleton-${n}`" />
          </template>
          <tr v-else-if="rows.length === 0">
            <td colspan="10" class="px-3 py-16 text-center text-sm text-text-muted">暂无数据</td>
          </tr>
          <template v-if="(skeletonPending || loading) && rows.length > 0">
            <LogSkeletonRow v-for="n in APPEND_SKELETON_ROWS" :key="`append-skeleton-${n}`" />
          </template>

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
      </div>

      <div
        ref="scrollbarTrack"
        class="absolute z-20 w-2 cursor-pointer rounded-full bg-black/5 transition-opacity duration-200"
        :class="
          scrollbarVisible && (scrollbarHovered || scrollbarActive || scrollbarDragging)
            ? 'opacity-100'
            : 'pointer-events-none opacity-0'
        "
        :style="scrollbarTrackStyle"
        aria-hidden="true"
        @click.self="onTrackClick"
      >
        <div
          ref="scrollbarThumb"
          class="absolute inset-x-0.5 top-0 rounded-full bg-black/25 transition-colors hover:bg-black/40 active:bg-black/45"
          :class="scrollbarDragging ? 'cursor-grabbing' : 'cursor-grab'"
          :style="scrollbarThumbStyle"
          @pointerdown.stop.prevent="onThumbPointerDown"
          @pointermove="onThumbPointerMove"
          @pointerup="onThumbPointerUp"
          @pointercancel="onThumbPointerUp"
        ></div>
      </div>
    </div>

    <div class="shrink-0 text-center text-xs text-text-muted" aria-live="polite">
      {{ jumpSkeleton || loading ? '正在加载…' : hasMore ? '向下滚动加载更多日志' : rows.length ? '已加载全部日志' : '' }}
    </div>
  </div>
</template>
