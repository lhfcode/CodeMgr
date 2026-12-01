<script setup lang="ts">
/**
 * 冲突文件查看与解决：
 * - 双栏对比（Beyond Compare 风格，默认）：左右两栏为「全部取本地 / 全部取传入」的完整结果，按冲突块逐块选择
 * - 逐块视图：只列出冲突块，紧凑处理多处小冲突
 * 两种视图共享同一份 choices，切换不丢选择
 */
import { computed, reactive, ref, watch } from "vue";
import { api, type BlockChoice, type ConflictFile, type Project } from "../api";
import SideBySideCompare from "./SideBySideCompare.vue";

const props = defineProps<{ project: Project; file: string }>();
const emit = defineEmits<{ resolved: [] }>();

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

const viewMode = ref<ViewMode>(loadViewMode());
watch(viewMode, (v) => {
  try {
    localStorage.setItem(VIEW_PREF_KEY, v);
  } catch {
    // 忽略持久化失败
  }
});

const conflict = ref<ConflictFile | null>(null);
const loading = ref(false);
const message = ref<{ type: "success" | "error" | "info"; text: string } | null>(
  null,
);

// 每个冲突块的选择：start_line -> "ours"|"theirs"|"both"
const choices = reactive<Record<number, string>>({});

async function load() {
  loading.value = true;
  message.value = null;
  try {
    conflict.value = await api.getConflict(props.project.path, props.file);
    for (const k of Object.keys(choices)) delete choices[Number(k)];
    for (const b of conflict.value.blocks) choices[b.start_line] = "ours";
    // 旧后端无 compare 数据时退回逐块视图
    if (!conflict.value.compare?.rows?.length) viewMode.value = "blocks";
  } catch (e) {
    conflict.value = { path: props.file, blocks: [], compare: { local: [], remote: [], rows: [] } };
    message.value = { type: "error", text: String(e) };
  } finally {
    loading.value = false;
  }
}

watch(
  () => [props.project.path, props.file],
  () => load(),
  { immediate: true },
);

const blockCount = computed(() => conflict.value?.blocks.length ?? 0);
const compareAvailable = computed(
  () => (conflict.value?.compare?.rows.length ?? 0) > 0,
);
const allChosen = computed(
  () => conflict.value?.blocks.every((b) => choices[b.start_line]) ?? false,
);

function setAll(v: string) {
  for (const b of conflict.value?.blocks ?? []) choices[b.start_line] = v;
}

/** 双栏视图里点选保留侧 */
function onChoose(startLine: number, value: string) {
  choices[startLine] = value;
}

const resolving = ref(false);

async function resolveAndMark() {
  if (!conflict.value) return;
  resolving.value = true;
  message.value = null;
  try {
    const resolutions: BlockChoice[] = conflict.value.blocks.map((b) => ({
      start_line: b.start_line,
      choice: (choices[b.start_line] as BlockChoice["choice"]) || "ours",
    }));
    await api.resolveBlocks(props.project.path, props.file, resolutions);
    await api.markResolved(
      props.project.path,
      props.project.vcs,
      [props.file],
    );
    message.value = { type: "success", text: "已解决并标记" };
    emit("resolved");
  } catch (e) {
    message.value = { type: "error", text: String(e) };
  } finally {
    resolving.value = false;
  }
}

async function openInEditor() {
  try {
    await api.openIn(props.project.path, "vscode");
  } catch (e) {
    message.value = { type: "error", text: String(e) };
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
        <n-alert
          v-if="message"
          :type="message.type"
          closable
          @close="message = null"
          style="margin-bottom: 10px"
        >
          {{ message.text }}
        </n-alert>

        <n-empty
          v-if="conflict && blockCount === 0 && !loading"
          description="未检测到冲突标记（<<<<<<< >>>>>>>），可能需要手动编辑解决"
          style="padding: 40px 0"
        >
          <template #extra>
            <n-space>
              <n-button size="small" @click="openInEditor">用 VS Code 打开</n-button>
            </n-space>
          </template>
        </n-empty>

        <template v-if="blockCount > 0">
          <div class="toolbar">
            <div class="toolbar-left">
              <span class="hint">共 {{ blockCount }} 处冲突</span>
              <n-button size="tiny" @click="setAll('ours')">全部保留本地</n-button>
              <n-button size="tiny" @click="setAll('theirs')">全部保留传入</n-button>
            </div>
            <n-radio-group v-model:value="viewMode" size="small">
              <n-radio-button value="compare">双栏对比</n-radio-button>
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
                @choose="onChoose"
              />
            </template>

            <template v-else>
              <div v-for="b in conflict!.blocks" :key="b.start_line" class="block">
                <div class="block-head">
                  <span>冲突 @ 行 {{ b.start_line }} - {{ b.end_line }}</span>
                  <n-radio-group
                    v-model:value="choices[b.start_line]"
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
              :disabled="!allChosen"
              :loading="resolving"
              @click="resolveAndMark"
            >
              写入并标记已解决
            </n-button>
            <n-button @click="openInEditor">用 VS Code 手动编辑</n-button>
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
