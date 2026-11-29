<script setup lang="ts">
/**
 * 变更页：文件列表 + 单文件 diff + 提交入口
 */
import { computed, ref, watch } from "vue";
import { api, type DiffResult, type FileChange, type Project } from "../../api";
import { useProjectStore } from "../../stores/projects";
import DiffViewer from "../DiffViewer.vue";
import CommitDialog from "../CommitDialog.vue";

const props = defineProps<{ project: Project }>();
const emit = defineEmits<{ refreshed: []; gotoConflict: [] }>();

const projectStore = useProjectStore();

const selectedFile = ref<FileChange | null>(null);
const diff = ref<DiffResult | null>(null);
const diffLoading = ref(false);

const checked = ref<string[]>([]);
const commitShow = ref(false);
/** 提交成功后的可撤销横幅 */
const undoBanner = ref(false);

const status = computed(() => projectStore.statuses[props.project.path]);
const changes = computed(() => status.value?.changes ?? []);

const sortedChanges = computed(() => {
  const order = (s: string) =>
    s === "conflict" ? 0 : s === "untracked" ? 2 : 1;
  return [...changes.value].sort(
    (a, b) => order(a.status) - order(b.status) || a.path.localeCompare(b.path),
  );
});

const checkedFiles = computed(() =>
  sortedChanges.value.filter((c) => checked.value.includes(c.path)),
);
const untrackedChecked = computed(() =>
  checkedFiles.value.filter((c) => c.status === "untracked").map((c) => c.path),
);

const statusTag: Record<string, { label: string; type: "default" | "success" | "info" | "warning" | "error" }> = {
  modified: { label: "M", type: "warning" },
  added: { label: "A", type: "success" },
  added_staged: { label: "A", type: "success" },
  deleted: { label: "D", type: "error" },
  renamed: { label: "R", type: "info" },
  copied: { label: "C", type: "info" },
  replaced: { label: "R", type: "warning" },
  untracked: { label: "?", type: "default" },
  conflict: { label: "!", type: "error" },
  missing: { label: "!", type: "error" },
};

function statusLabel(c: FileChange) {
  if (c.conflict) return "冲突";
  const t = statusTag[c.status];
  if (c.staged && c.status !== "untracked") return "已暂存 · " + (t?.label ?? "");
  return t?.label ?? c.status;
}

const conflictFiles = computed(() => changes.value.filter((c) => c.conflict));

async function clickFile(c: FileChange) {
  selectedFile.value = c;
  diffLoading.value = true;
  diff.value = null;
  try {
    diff.value = await api.getDiff(
      props.project.path,
      props.project.vcs,
      c.path,
      c.status === "untracked",
    );
  } catch (e) {
    window.$message?.error(String(e));
  } finally {
    diffLoading.value = false;
  }
}

function checkAllTracked(v: boolean) {
  checked.value = v
    ? sortedChanges.value.filter((c) => c.status !== "untracked").map((c) => c.path)
    : [];
}

const allTrackedChecked = computed(() => {
  const tracked = sortedChanges.value.filter((c) => c.status !== "untracked");
  return (
    tracked.length > 0 &&
    tracked.every((c) => checked.value.includes(c.path))
  );
});

watch(
  () => props.project.path,
  () => {
    selectedFile.value = null;
    diff.value = null;
    checked.value = [];
  },
);

function onCommitDone(_ok: boolean) {
  checked.value = [];
  selectedFile.value = null;
  diff.value = null;
  // git 提交可撤销
  undoBanner.value = props.project.vcs === "git";
  projectStore.refreshStatus(props.project.path);
  emit("refreshed");
}

async function undoCommit() {
  undoBanner.value = false;
  try {
    await api.undoLastCommit(props.project.path, props.project.vcs);
    window.$message?.success("已撤销最近一次提交（改动保留在暂存区）");
    projectStore.refreshStatus(props.project.path);
    emit("refreshed");
  } catch (e) {
    window.$message?.error(String(e));
  }
}
</script>

<template>
  <div class="changes">
    <div v-if="undoBanner" class="undo-banner">
      <span>提交完成。</span>
      <a @click="undoCommit">撤销</a>
      <a style="color: #999" @click="undoBanner = false">关闭</a>
    </div>
    <n-alert
      v-if="conflictFiles.length > 0"
      type="error"
      :bordered="false"
      style="margin-bottom: 10px"
    >
      有 {{ conflictFiles.length }} 个文件存在冲突，
      <a
        style="cursor: pointer; text-decoration: underline"
        @click="$emit('gotoConflict')"
      >前往冲突页处理</a>
    </n-alert>

    <n-alert v-if="status?.error" type="error" :bordered="false" style="margin-bottom: 10px">
      {{ status.error }}
    </n-alert>

    <div class="changes-layout">
      <div class="file-list">
        <div class="file-list-head">
          <n-checkbox
            size="small"
            :checked="allTrackedChecked"
            @update:checked="checkAllTracked"
          >
            选择已跟踪文件
          </n-checkbox>
          <n-button
            size="tiny"
            type="primary"
            :disabled="checkedFiles.length === 0"
            @click="commitShow = true"
          >
            提交所选（{{ checkedFiles.length }}）
          </n-button>
        </div>
        <div
          v-for="c in sortedChanges"
          :key="c.path"
          class="file-row"
          :class="{ selected: selectedFile?.path === c.path }"
          @click="clickFile(c)"
        >
          <n-checkbox
            v-if="c.status !== 'conflict'"
            size="small"
            style="flex: none"
            :checked="checked.includes(c.path)"
            @click.stop
            @update:checked="
              (v: boolean) =>
                (checked = v
                  ? [...checked, c.path]
                  : checked.filter((p) => p !== c.path))
            "
          />
          <span class="file-path" :title="c.path">{{ c.path }}</span>
          <n-tag
            size="tiny"
            round
            :bordered="false"
            :type="c.conflict ? 'error' : (statusTag[c.status]?.type ?? 'default')"
          >
            {{ statusLabel(c) }}
          </n-tag>
        </div>
        <n-empty
          v-if="sortedChanges.length === 0"
          description="没有变更文件"
          size="small"
          style="margin-top: 40px"
        />
      </div>

      <div class="diff-panel">
        <n-spin :show="diffLoading">
          <DiffViewer :diff="diff" style="height: 100%" />
        </n-spin>
      </div>
    </div>

    <CommitDialog
      v-model:show="commitShow"
      :project="project"
      :files="checkedFiles.map((c) => c.path)"
      :untracked-files="untrackedChecked"
      @done="onCommitDone"
    />
  </div>
</template>

<style scoped>
.changes {
  height: 100%;
  display: flex;
  flex-direction: column;
  box-sizing: border-box;
}
.undo-banner {
  display: flex;
  align-items: center;
  gap: 12px;
  padding: 8px 12px;
  margin-bottom: 10px;
  border-radius: 6px;
  background: #e6f7ff;
  border: 1px solid #91d5ff;
  font-size: 13px;
}
.undo-banner a {
  color: #2080f0;
  cursor: pointer;
  text-decoration: underline;
}
.changes-layout {
  flex: 1;
  min-height: 0;
  display: grid;
  grid-template-columns: 320px 1fr;
  gap: 12px;
}
.file-list {
  overflow: auto;
  border: 1px solid rgba(128, 128, 128, 0.18);
  border-radius: 6px;
  min-height: 0;
}
.file-list-head {
  position: sticky;
  top: 0;
  z-index: 1;
  display: flex;
  justify-content: space-between;
  align-items: center;
  padding: 8px 10px;
  background: var(--n-color, #fff);
  border-bottom: 1px solid rgba(128, 128, 128, 0.18);
}
.file-row {
  display: flex;
  align-items: center;
  gap: 6px;
  padding: 5px 10px;
  cursor: pointer;
  font-size: 12.5px;
}
.file-row:hover {
  background: rgba(128, 128, 128, 0.08);
}
.file-row.selected {
  background: rgba(0, 120, 212, 0.12);
}
.file-path {
  flex: 1;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  font-family: Consolas, monospace;
}
.diff-panel {
  min-width: 0;
  min-height: 0;
  display: flex;
  flex-direction: column;
}
</style>
