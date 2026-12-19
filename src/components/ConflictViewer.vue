<script setup lang="ts">
/**
 * 冲突文件查看与解决：
 * - 双栏对比（Beyond Compare 风格，默认）：左右两栏为「全部取本地 / 全部取传入」的完整结果，按冲突块逐块选择
 * - 逐块视图：只列出冲突块，紧凑处理多处小冲突
 * 两种视图共享同一份 choices，切换不丢选择
 */
import { computed, reactive, ref, watch, onScopeDispose } from "vue";
import { api, type BlockChoice, type ConflictFile, type Project, type ResolveMarkResult } from "../api";
import SideBySideCompare from "./SideBySideCompare.vue";

// 切到非文本冲突可能卸载本组件；使用回调确保已完成的写入仍通知原项目。
const props = defineProps<{
  project: Project;
  file: string;
  revision?: number;
  onResolved: (path: string, file: string) => void;
}>();

type ViewMode = "compare" | "blocks";
const VIEW_PREF_KEY = "codemgr.conflict-view-mode";

function loadViewMode(): ViewMode {
  try {
    const v = localStorage.getItem(VIEW_PREF_KEY);
    if (v === "blocks" || v === "compare") return v;
  } catch {
    // localStorage 不可用时用默认值
  }
  return "compare";
}

const preferredMode = ref<ViewMode>(loadViewMode());

const conflict = ref<ConflictFile | null>(null);
const loading = ref(false);
const message = ref<{ type: "success" | "error" | "info"; text: string } | null>(
  null,
);

// 每个冲突块的选择：start_line -> "ours"|"theirs"|"both"
type Choice = BlockChoice["choice"];
type Choices = Partial<Record<number, Choice>>;
const choices = reactive<Choices>({});
const pendingMark = ref<string | null>(null);

const resolving = ref(false);
let generation = 0;
onScopeDispose(() => { generation++; });

// 连续刷新时上一请求尚未返回，仍须保留上一次已展示快照的选择。
let saved: { snapshot: string; choices: Choices } | null = null;
async function load(preserveChoices = false) {
  if (!preserveChoices) saved = null;
  else if (conflict.value) saved = { snapshot: conflict.value.snapshot, choices: { ...choices } };
  const previous = saved;
  const token = ++generation;
  const { path, vcs } = props.project;
  const file = props.file;
  pendingMark.value = null;
  loading.value = true;
  resolving.value = false;
  conflict.value = null;
  message.value = null;
  for (const k of Object.keys(choices)) delete choices[Number(k)];
  try {
    const data = await api.getConflict(path, file);
    if (token !== generation) return;
    if (typeof data.snapshot !== "string" || data.path !== file || !Array.isArray(data.blocks)) {
      throw new Error("冲突数据不完整");
    }
    // 仅在无冲突块时查询；回到曾写入的文件（包括自动解决）仍可单独重试标记。
    if (!data.blocks.length) {
      const receipt = await api.getPendingMark(path, vcs, file);
      if (token !== generation) return;
      pendingMark.value = receipt;
    }
    saved = null;
    conflict.value = data;
    if (previous?.snapshot === data.snapshot) Object.assign(choices, previous.choices);
  } catch (e) {
    if (token === generation) message.value = { type: "error", text: `${String(e)}（请刷新冲突视图后重试）` };
  } finally {
    if (token === generation) loading.value = false;
  }
}

watch(
  () => [props.project.path, props.project.vcs, props.file],
  () => load(),
  { immediate: true, flush: "sync" },
);

// 本页操作完成后重新读取；相同快照保留人工选择。写入中由写入结果接管。
watch(() => props.revision, () => {
  if (!resolving.value) void load(true);
});

const blockCount = computed(() => conflict.value?.blocks.length ?? 0);
const compareAvailable = computed(
  () => (conflict.value?.compare?.rows.length ?? 0) > 0,
);
// 当前文件缺少对齐行时仅回退显示，不覆盖用户上次主动选择的默认视图。
const viewMode = computed<ViewMode>({
  get: () => compareAvailable.value ? preferredMode.value : "blocks",
  set: (mode) => {
    if (!compareAvailable.value || preferredMode.value === mode) return;
    preferredMode.value = mode;
    try { localStorage.setItem(VIEW_PREF_KEY, mode); } catch { /* 存储不可用仍可在当前会话切换 */ }
  },
});
const chosenCount = computed(() => conflict.value?.blocks.filter(b => choices[b.start_line]).length ?? 0);
const allChosen = computed(() => blockCount.value > 0 && chosenCount.value === blockCount.value);

function setAll(v: Choice) {
  if (resolving.value) return;
  for (const b of conflict.value?.blocks ?? []) choices[b.start_line] = v;
}

/** 双栏视图里点选保留侧 */
function onChoose(startLine: number, value: Choice) {
  if (resolving.value) return;
  choices[startLine] = value;
}

async function resolveAndMark() {
  const data = conflict.value;
  if (!data || loading.value || resolving.value || !allChosen.value) return;
  const { path, vcs } = props.project;
  const file = props.file;
  const resolutions: BlockChoice[] = data.blocks.map(b => ({
    start_line: b.start_line,
    choice: choices[b.start_line]!,
  }));
  await finishMark(() => api.resolveAndMark(path, vcs, file, resolutions, data.snapshot), false);
}

async function retryMark() {
  const receipt = pendingMark.value;
  if (!receipt || loading.value || resolving.value) return;
  const { path, vcs } = props.project;
  const file = props.file;
  await finishMark(() => api.retryMarkResolved(path, vcs, file, receipt), true);
}

async function finishMark(operation: () => Promise<ResolveMarkResult>, retry: boolean) {
  const token = generation;
  const { path } = props.project;
  const { file, onResolved } = props;
  resolving.value = true;
  message.value = null;
  try {
    const result = await operation();
    if (result.status === "mark_pending") {
      if (token === generation) {
        conflict.value = null;
        pendingMark.value = result.token;
        message.value = { type: "error", text: "标记失败：" + result.message };
      }
      return;
    }
    if (result.status === "written_stale") {
      if (token === generation) {
        conflict.value = null;
        pendingMark.value = null;
        message.value = { type: "error", text: "文件内容已写入，但状态已变化：" + result.message + "；请刷新并检查文件。" };
      }
      return;
    }
    if (result.status !== "resolved") throw new Error("未收到有效的标记结果");
    if (token === generation) {
      conflict.value = null;
      pendingMark.value = null;
      message.value = { type: "success", text: "已解决并标记" };
    }
    onResolved(path, file);
  } catch (e) {
    if (token === generation) {
      conflict.value = null;
      pendingMark.value = null;
      const prefix = retry ? "未能重试标记：" : "未能完成解决操作：";
      message.value = { type: "error", text: prefix + String(e) + "；请刷新冲突视图并检查文件状态。" };
    }
  } finally {
    if (token === generation) resolving.value = false;
  }
}

async function openInEditor(line?: number) {
  const token = generation;
  try {
    await api.openIn(props.project.path, "vscode", props.file, line);
  } catch (e) {
    if (token === generation) message.value = { type: "error", text: String(e) };
  }
}
</script>

<template>
  <div class="conflict-viewer">
    <n-spin
      :show="loading"
      style="height: 100%; display: flex; flex-direction: column"
      content-style="flex: 1; min-height: 0; display: flex; flex-direction: column"
    >
      <div class="cv-inner">
        <div class="toolbar">
          <n-button size="tiny" :disabled="resolving" @click="load()">刷新冲突视图</n-button>
        </div>
        <n-alert
          v-if="message"
          :type="message.type"
          closable
          @close="message = null"
          style="margin-bottom: 10px"
        >
          {{ message.text }}
        </n-alert>

        <div v-if="pendingMark" class="toolbar" role="status">
          <span>文件内容已写入，但尚未标记为已解决。</span>
          <n-button type="primary" :loading="resolving" :disabled="resolving" @click="retryMark">仅重试标记</n-button>
        </div>
        <n-empty
          v-else-if="conflict && blockCount === 0 && !loading"
          description="未检测到冲突标记（<<<<<<< >>>>>>>），可能需要手动编辑解决"
          style="padding: 40px 0"
        >
          <template #extra>
            <n-space>
              <n-button size="small" @click="openInEditor()">用 VS Code 打开文件</n-button>
            </n-space>
          </template>
        </n-empty>

        <template v-if="blockCount > 0">
          <div class="toolbar">
            <div class="toolbar-left">
              <span class="hint">已选择 {{ chosenCount }} / {{ blockCount }} 处冲突</span>
              <n-button size="tiny" :disabled="resolving" @click="setAll('ours')">全部保留本地</n-button>
              <n-button size="tiny" :disabled="resolving" @click="setAll('theirs')">全部保留传入</n-button>
            </div>
            <n-radio-group v-model:value="viewMode" size="small">
              <n-radio-button value="compare" :disabled="!compareAvailable" :title="compareAvailable ? undefined : '当前文件无可用的双栏对比数据'">双栏对比</n-radio-button>
              <n-radio-button value="blocks">逐块视图</n-radio-button>
            </n-radio-group>
          </div>

          <div class="view-body">
            <template v-if="viewMode === 'compare' && compareAvailable">
              <div class="cmp-hint">
                左右两栏为「冲突块全部取本地 / 全部取传入」后的完整文件；在红色冲突条上选择保留哪一侧，两栏行号始终对齐。
              </div>
              <SideBySideCompare
                :compare="conflict!.compare"
                :blocks="conflict!.blocks"
                :choices="choices"
                :disabled="resolving"
                @choose="onChoose"
              />
            </template>

            <template v-else>
              <div v-for="b in conflict!.blocks" :key="b.start_line" class="block">
                <div class="block-head">
                  <n-button text @click="openInEditor(b.start_line)" title="在 VS Code 中定位此冲突">冲突 @ 行 {{ b.start_line }} - {{ b.end_line }}</n-button>
                  <n-radio-group
                    :value="choices[b.start_line] ?? null"
                    :disabled="resolving"
                    @update:value="(v) => onChoose(b.start_line, v)"
                    size="small"
                  >
                    <n-radio-button value="ours">保留本地</n-radio-button>
                    <n-radio-button value="theirs">保留传入</n-radio-button>
                    <n-radio-button value="both">两者都保留</n-radio-button>
                  </n-radio-group>
                </div>
                <div class="block-body">
                  <div class="side ours">
                    <div class="side-title">本地 ({{ b.ours.length }} 行)</div>
                    <pre>{{ b.ours.join("\n") }}</pre>
                  </div>
                  <div class="side theirs">
                    <div class="side-title">传入 ({{ b.theirs.length }} 行)</div>
                    <pre>{{ b.theirs.join("\n") }}</pre>
                  </div>
                </div>
              </div>
            </template>
          </div>

          <div class="actions">
            <n-button
              type="primary"
              :disabled="!allChosen || resolving"
              :loading="resolving"
              @click="resolveAndMark"
            >
              写入并标记已解决
            </n-button>
            <n-button @click="openInEditor(conflict?.blocks[0]?.start_line)">用 VS Code 手动编辑</n-button>
          </div>
        </template>
      </div>
    </n-spin>
  </div>
</template>

<style scoped>
.conflict-viewer {
  height: 100%;
  min-height: 0;
  display: flex;
  flex-direction: column;
  box-sizing: border-box;
  padding: 4px 2px;
}
.cv-inner {
  flex: 1;
  min-height: 0;
  display: flex;
  flex-direction: column;
}
.toolbar {
  flex: none;
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 10px;
  flex-wrap: wrap;
  margin-bottom: 8px;
}
.toolbar-left {
  display: flex;
  align-items: center;
  gap: 8px;
}
.hint {
  color: #888;
  font-size: 13px;
}
.view-body {
  flex: 1;
  min-height: 0;
  overflow: auto;
}
.cmp-hint {
  margin-bottom: 8px;
  color: #999;
  font-size: 12px;
  line-height: 1.5;
}
.block {
  border: 1px solid #ffd3d6;
  border-radius: 6px;
  margin-bottom: 12px;
  overflow: hidden;
}
.block-head {
  display: flex;
  justify-content: space-between;
  align-items: center;
  padding: 6px 10px;
  background: #fff1f2;
  font-size: 12.5px;
  color: #b91c1c;
}
.block-body {
  display: grid;
  grid-template-columns: 1fr 1fr;
  gap: 0;
}
.side {
  min-width: 0;
}
.side:first-child {
  border-right: 1px dashed #f0d0d3;
}
.side-title {
  padding: 4px 10px;
  font-size: 12px;
  color: #666;
  background: #fafafa;
  border-bottom: 1px solid #f0f0f0;
}
.side pre {
  margin: 0;
  padding: 8px 10px;
  font-family: "Cascadia Code", Consolas, monospace;
  font-size: 12.5px;
  line-height: 1.55;
  white-space: pre-wrap;
  word-break: break-all;
  min-height: 20px;
}
.actions {
  flex: none;
  display: flex;
  align-items: center;
  gap: 10px;
  margin-top: 8px;
  padding-top: 8px;
  border-top: 1px solid rgba(128, 128, 128, 0.12);
}
</style>
