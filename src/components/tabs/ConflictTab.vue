<script setup lang="ts">
/**
 * 冲突页：左侧冲突文件列表（文本/manual 分流），右侧解决视图；
 * 支持一键自动解决（安全规则）与撤销
 */
import { computed, ref, watch } from "vue";
import {
  api,
  type AutoResolveFileResult,
  type Project,
} from "../../api";
import { useProjectStore } from "../../stores/projects";
import ConflictViewer from "../ConflictViewer.vue";

const props = defineProps<{ project: Project }>();
const emit = defineEmits<{ refreshed: [] }>();

const projectStore = useProjectStore();
const selectedFile = ref<string | null>(null);

const status = computed(() => projectStore.statuses[props.project.path]);
const conflictFiles = computed(() =>
  (status.value?.changes ?? []).filter((c) => c.conflict),
);

const selectedChange = computed(() =>
  conflictFiles.value.find((f) => f.path === selectedFile.value),
);

/** 本会话已解决（可撤销）的文件 */
const resolvedFiles = ref<string[]>([]);
/** 自动解决报告 */
const autoReport = ref<AutoResolveFileResult[] | null>(null);
const reportShow = ref(false);
const autoRunning = ref(false);

watch(
  () => props.project.path,
  () => {
    selectedFile.value = null;
    resolvedFiles.value = [];
    autoReport.value = null;
  },
);

async function onResolved(file?: string) {
  projectStore.refreshStatus(props.project.path);
  emit("refreshed");
  if (file && !resolvedFiles.value.includes(file)) {
    resolvedFiles.value.push(file);
  }
}

async function unresolve(file: string) {
  try {
    await api.unresolveConflict(props.project.path, props.project.vcs, file);
    resolvedFiles.value = resolvedFiles.value.filter((f) => f !== file);
    projectStore.refreshStatus(props.project.path);
    emit("refreshed");
    window.$message?.info("已恢复冲突状态");
  } catch (e) {
    window.$message?.error(String(e));
  }
}

/** 逐个恢复本会话解决的冲突文件 */
async function unresolveAll() {
  for (const f of [...resolvedFiles.value]) {
    await unresolve(f);
  }
}

/** 一键自动解决（对全部文本冲突文件） */
async function autoResolveAll() {
  autoRunning.value = true;
  autoReport.value = null;
  try {
    const textFiles = conflictFiles.value
      .filter((f) => f.conflict_kind === "text")
      .map((f) => f.path);
    if (textFiles.length === 0) {
      window.$message?.info("没有可自动解决的文本冲突");
      return;
    }
    const results = await api.autoResolveConflicts(
      props.project.path,
      props.project.vcs,
      textFiles,
    );
    autoReport.value = results;
    reportShow.value = true;
    const ok = results.filter((r) => r.resolved_blocks > 0).length;
    const blocks = results.reduce((s, r) => s + r.resolved_blocks, 0);
    window.$message?.success(`自动解决了 ${ok} 个文件中的 ${blocks} 个冲突块`);
    for (const r of results) {
      // 只有整份文件都被自动解决才计入“已解决”；部分解决的仍需人工
      if (r.resolved_blocks > 0 && !r.skipped) onResolved(r.file);
    }
    projectStore.refreshStatus(props.project.path);
    emit("refreshed");
  } catch (e) {
    window.$message?.error(String(e));
  } finally {
    autoRunning.value = false;
  }
}

const kindLabel = (f: { conflict_kind: string; conflict_blocks: number | null }) => {
  switch (f.conflict_kind) {
    case "binary":
      return "二进制冲突";
    case "deleted":
      return "双方删除";
    case "delete_modify":
      return "删除/修改冲突";
    case "text":
      return f.conflict_blocks != null
        ? `${f.conflict_blocks} 处冲突`
        : "文本冲突";
    default:
      return "冲突";
  }
};

const textFiles = computed(() =>
  conflictFiles.value.filter((f) => f.conflict_kind === "text"),
);

async function resolveManual(file: string, side: "ours" | "theirs") {
  const f = conflictFiles.value.find((x) => x.path === file);
  try {
    await api.resolveManualSide(
      props.project.path,
      props.project.vcs,
      file,
      side,
      f?.conflict_kind ?? "",
    );
    onResolved(file);
  } catch (e) {
    window.$message?.error(String(e));
  }
}

function onResolvedRefresh() {
  onResolved(selectedFile.value ?? undefined);
}

function openEditor() {
  api
    .openIn(props.project.path, "vscode")
    .catch((e) => window.$message?.error(String(e)));
}
</script>

<template>
  <div class="conflict-tab">
    <n-empty
      v-if="conflictFiles.length === 0"
      description="没有冲突文件 🎉"
      style="margin-top: 60px"
    />
    <div v-else class="conflict-layout">
      <div class="file-col">
        <n-space vertical size="small" style="margin-bottom: 8px">
          <n-button
            size="small"
            type="primary"
            block
            :loading="autoRunning"
            :disabled="textFiles.length === 0"
            @click="autoResolveAll"
          >
            ⚡ 一键自动解决（{{ textFiles.length }} 个文本冲突）
          </n-button>
          <n-button
            v-if="resolvedFiles.length > 0"
            size="tiny"
            block
            @click="unresolveAll"
            title="将已解决的冲突文件恢复到冲突状态"
          >
            恢复冲突（{{ resolvedFiles.length }} 个已解决）
          </n-button>
        </n-space>
        <div
          v-for="f in conflictFiles"
          :key="f.path"
          class="cf-item"
          :class="{ active: selectedFile === f.path }"
          @click="selectedFile = f.path"
        >
          <span class="cf-path">{{ f.path }}</span>
          <span class="cf-kind">{{ kindLabel(f) }}</span>
        </div>
      </div>
      <div class="viewer-col">
        <!-- manual 冲突：快捷按钮 -->
        <div v-if="selectedChange && selectedChange.conflict_kind !== 'text'" class="manual-view">
          <n-alert type="warning" :bordered="false" style="margin-bottom: 14px">
            这是一个<strong>{{ kindLabel(selectedChange) }}</strong>（无冲突标记），
            请选择保留一侧，或用编辑器手动处理：
            <div style="margin-top: 4px; color: #999; font-size: 12px">
              {{ selectedChange.path }}
            </div>
          </n-alert>
          <n-space size="large" justify="center" style="margin-top: 30px">
            <n-button
              size="large"
              @click="resolveManual(selectedChange.path, 'ours')"
            >
              保留本地（ours）
            </n-button>
            <n-button
              size="large"
              @click="resolveManual(selectedChange.path, 'theirs')"
            >
              保留传入（theirs）
            </n-button>
            <n-button size="large" @click="openEditor">
              VS Code 手动处理
            </n-button>
          </n-space>
        </div>
        <!-- 文本冲突：块级解决视图 -->
        <ConflictViewer
          v-else-if="selectedFile"
          :project="project"
          :file="selectedFile"
          @resolved="onResolvedRefresh"
        />
        <n-empty
          v-else
          description="选择左侧冲突文件查看详情"
          style="margin-top: 60px"
        />
      </div>
    </div>

    <!-- 自动解决报告 -->
    <n-modal v-if="autoReport" v-model:show="reportShow">
      <n-card
        title="自动解决报告"
        style="width: 720px"
        :bordered="false"
        closable
        @close="reportShow = false"
      >
        <div v-for="r in autoReport" :key="r.file" class="report-item">
          <div class="report-head">
            <span class="report-file">{{ r.file }}</span>
            <n-tag
              size="small"
              round
              :type="r.resolved_blocks > 0 ? 'success' : 'warning'"
            >
              {{ r.resolved_blocks }}/{{ r.total_blocks }} 块
            </n-tag>
          </div>
          <div v-if="r.skipped && r.resolved_blocks === 0" class="report-skip">
            跳过：{{ r.skip_reason }}
          </div>
          <div v-else-if="r.skipped" class="report-skip">
            部分完成：{{ r.skip_reason }}
          </div>
          <div v-for="d in r.decisions" :key="d.start_line" class="report-decision">
            <n-tag size="tiny" :bordered="false" :type="d.choice === 'manual' ? 'warning' : 'info'">
              {{ d.choice === "manual" ? "人工" : d.choice === "ours" ? "取本地" : "取传入" }}
            </n-tag>
            <span>行 {{ d.start_line }}：{{ d.reason }}</span>
          </div>
        </div>
        <template #footer>
          <n-space justify="end">
            <n-button type="primary" @click="reportShow = false">完成</n-button>
          </n-space>
        </template>
      </n-card>
    </n-modal>
  </div>
</template>

<style scoped>
.conflict-tab {
  height: 100%;
  box-sizing: border-box;
}
.conflict-layout {
  height: 100%;
  display: grid;
  grid-template-columns: 320px 1fr;
  gap: 12px;
  min-height: 0;
}
.file-col {
  overflow: auto;
  border: 1px solid rgba(128, 128, 128, 0.18);
  border-radius: 6px;
  padding: 6px;
}
.cf-item {
  padding: 7px 10px;
  border-radius: 5px;
  cursor: pointer;
  font-size: 12.5px;
  display: flex;
  flex-direction: column;
  gap: 2px;
}
.cf-item:hover {
  background: rgba(128, 128, 128, 0.08);
}
.cf-item.active {
  background: rgba(203, 36, 49, 0.12);
}
.cf-path {
  font-family: Consolas, monospace;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.cf-kind {
  font-size: 11px;
  color: #d03050;
}
.viewer-col {
  min-width: 0;
  min-height: 0;
  display: flex;
  flex-direction: column;
}
.manual-view {
  padding: 20px;
}
.report-item {
  border-bottom: 1px solid rgba(128, 128, 128, 0.15);
  padding: 8px 0;
}
.report-head {
  display: flex;
  justify-content: space-between;
  align-items: center;
}
.report-file {
  font-family: Consolas, monospace;
  font-size: 12.5px;
}
.report-skip {
  color: #f0a020;
  font-size: 12px;
  margin-top: 2px;
}
.report-decision {
  display: flex;
  align-items: center;
  gap: 6px;
  font-size: 12px;
  color: #666;
  margin-top: 3px;
}
</style>
