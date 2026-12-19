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
const resolvedByProject = ref(new Map<string, string[]>());
const resolvedFiles = computed(() => resolvedByProject.value.get(props.project.path) ?? []);
const viewRevision = ref(0);
function invalidate(path: string, files: string[]) {
  if (props.project.path === path && selectedFile.value && files.includes(selectedFile.value)) {
    viewRevision.value++;
  }
}
/** 自动解决报告 */
const autoReport = ref<AutoResolveFileResult[] | null>(null);
const reportShow = ref(false);
const autoRunning = ref(false);

let autoGeneration = 0;
watch(
  () => props.project.path,
  () => {
    selectedFile.value = null;
    autoRunning.value = false;
    autoGeneration++;
    reportShow.value = false;
    autoReport.value = null;
  },
);

function recordResolved(path: string, file: string) {
  const files = resolvedByProject.value.get(path) ?? [];
  if (!files.includes(file)) resolvedByProject.value.set(path, [...files, file]);
}

function refresh(path: string) {
  void projectStore.refreshStatus(path);
  if (props.project.path === path) emit("refreshed");
}

function onResolved(path: string, file: string) {
  recordResolved(path, file);
  invalidate(path, [file]);
  refresh(path);
}

async function unresolveAll() {
  const { path, vcs } = props.project;
  for (const file of [...resolvedFiles.value]) {
    try {
      await api.unresolveConflict(path, vcs, file);
      resolvedByProject.value.set(path, (resolvedByProject.value.get(path) ?? []).filter(f => f !== file));
      invalidate(path, [file]);
      if (props.project.path === path) window.$message?.info("已恢复冲突状态");
    } catch (e) {
      if (props.project.path === path) window.$message?.error(String(e));
    }
  }
  refresh(path);
}

// 全部块已写入但标记失败：与“仅写入部分块”及“未写入”区分。
function needsMark(r: AutoResolveFileResult) {
  return r.skipped && r.total_blocks > 0 && r.resolved_blocks === r.total_blocks;
}

function openPendingFile(file: string) {
  reportShow.value = false;
  selectedFile.value = file;
  invalidate(props.project.path, [file]);
}

/** 一键自动解决（对全部文本冲突文件） */
async function autoResolveAll() {
  if (autoRunning.value) return;
  const token = ++autoGeneration;
  const { path, vcs } = props.project;
  autoRunning.value = true;
  autoReport.value = null;
  const files = textFiles.value.map((f) => f.path);
  try {
    if (files.length === 0) {
      window.$message?.info("没有可自动解决的文本冲突");
      return;
    }
    const results = await api.autoResolveConflicts(path, vcs, files);
    for (const r of results) {
      if (r.resolved_blocks > 0 && !r.skipped) recordResolved(path, r.file);
    }
    if (token !== autoGeneration) return;
    autoReport.value = results;
    reportShow.value = true;
    const marked = results.filter(r => !r.skipped && r.total_blocks > 0 && r.resolved_blocks === r.total_blocks).length;
    const pending = results.filter(needsMark).length;
    const summary = `已标记 ${marked} 个文件，已写入 ${results.reduce((n, r) => n + r.resolved_blocks, 0)} 个冲突块`;
    if (pending) window.$message?.warning(summary + `；另有 ${pending} 个文件待标记`);
    else window.$message?.info(summary);
  } catch (e) {
    if (token === autoGeneration) window.$message?.error(String(e));
  } finally {
    invalidate(path, files);
    refresh(path);
    if (token === autoGeneration) autoRunning.value = false;
  }
}

const kindLabel = (f: { conflict_kind: string; conflict_blocks: number | null }) => {
  switch (f.conflict_kind) {
    case "property": return "SVN 属性冲突";
    case "tree": return "SVN 树冲突";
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
  const { path, vcs } = props.project;
  const f = conflictFiles.value.find((x) => x.path === file);
  try {
    await api.resolveManualSide(
      path,
      vcs,
      file,
      side,
      f?.conflict_kind ?? "",
    );
    onResolved(path, file);
  } catch (e) {
    if (props.project.path === path && selectedFile.value === file) window.$message?.error(String(e));
  }
}

function openEditor(file: string) {
  const { path } = props.project;
  api.openIn(path, "vscode", file).catch((e) => {
    if (props.project.path === path && selectedFile.value === file) window.$message?.error(String(e));
  });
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
            v-if="project.vcs === 'git' && resolvedFiles.length > 0"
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
        <!-- SVN 的属性和目录结构不能通过选择文件内容解决。 -->
        <n-alert v-if="project.vcs === 'svn' && selectedChange && selectedChange.conflict_kind !== 'text'" type="warning">
          {{ selectedChange.path }}：{{ kindLabel(selectedChange) }}。请在 SVN 客户端检查并解决，再刷新本页。
        </n-alert>
        <div v-else-if="selectedChange && selectedChange.conflict_kind !== 'text'" class="manual-view">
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
            <n-button size="large" @click="openEditor(selectedChange.path)">
              VS Code 手动处理
            </n-button>
          </n-space>
        </div>
        <!-- 文本冲突：块级解决视图 -->
        <ConflictViewer
          v-else-if="selectedChange"
          :project="project"
          :file="selectedChange.path"
          :revision="viewRevision"
          :on-resolved="onResolved"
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
              :type="!r.skipped && r.resolved_blocks > 0 ? 'success' : 'warning'"
            >
              {{ r.resolved_blocks }}/{{ r.total_blocks }} 块
            </n-tag>
          </div>
          <div v-if="needsMark(r)" class="report-skip">
            已写入，待标记：{{ r.skip_reason }}
            <n-button size="tiny" @click="openPendingFile(r.file)">查看并重试标记</n-button>
          </div>
          <div v-else-if="r.skipped && r.resolved_blocks === 0" class="report-skip">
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
