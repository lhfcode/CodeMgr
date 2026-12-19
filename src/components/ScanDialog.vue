<script setup lang="ts">
/**
 * 添加项目对话框：手动添加单个目录 或 批量扫描目录发现仓库
 */
import { computed, onBeforeUnmount, ref, watch } from "vue";
import { api, type ScanHit } from "../api";
import { projectPathKey, useProjectStore } from "../stores/projects";
import { useSettingsStore } from "../stores/settings";

const emit = defineEmits<{ close: [] }>();

const projectStore = useProjectStore();
const settingsStore = useSettingsStore();

const tab = ref<"scan" | "manual">("scan");
const show = defineModel<boolean>("show", { default: false });

// 批量扫描
const root = ref("D:\\code");
const depth = ref<number>(settingsStore.settings.scan_depth || 3);
const scanning = ref(false);
const hits = ref<ScanHit[]>([]);
const scanned = ref(false);
const emptyScanMessage = ref("");
const checkedPaths = ref<string[]>([]);

// 手动添加
const manualPath = ref("");

// 分组选择：可选已有分组，也可输入新分组名
const group = ref<string | null>(null);
const groupOptions = computed(() => {
  const set = new Set<string>();
  for (const p of projectStore.projects) {
    if (p.group) set.add(p.group);
  }
  return Array.from(set)
    .sort((a, b) => a.localeCompare(b))
    .map((g) => ({ label: g, value: g }));
});

// 开关弹窗即切换会话，不等待离场动画；仅保留扫描目录和深度。
let session = 0;
const detecting = ref(false);
const saving = ref(false); // 已发出的写入不能取消，跨会话保持互斥。
const submitting = computed(() => detecting.value || saving.value);
function resetSession() {
  session++;
  tab.value = "scan";
  manualPath.value = "";
  group.value = null;
  emptyScanMessage.value = "";
  hits.value = [];
  checkedPaths.value = [];
  scanned.value = false;
  scanning.value = false;
  detecting.value = false;
}
watch(show, resetSession, { flush: "sync" });
onBeforeUnmount(resetSession);

const registeredKeys = computed(() => new Set(projectStore.projects.map(p => projectPathKey(p.path))));
// 拖放等入口也可登记项目；同步剔除已登记行，但不重新选中用户取消的行。
watch(() => scanned.value ? registeredKeys.value : null, registered => {
  if (!registered || !hits.value.length) return;
  const remaining = hits.value.filter(h => !registered.has(projectPathKey(h.path)));
  if (remaining.length === hits.value.length) return;
  hits.value = remaining;
  checkedPaths.value = checkedPaths.value.filter(path => !registered.has(projectPathKey(path)));
}, { flush: "sync" });

function isCurrent(id: number) {
  return show.value && id === session;
}

async function doScan() {
  if (!show.value || scanning.value || submitting.value) return;
  const id = session;
  scanning.value = true;
  hits.value = [];
  checkedPaths.value = [];
  scanned.value = false;
  try {
    const found = await api.scanRepositories(root.value, depth.value || 1);
    if (!isCurrent(id)) return;
    const seen = new Set(registeredKeys.value);
    hits.value = found.filter(h => {
      const key = projectPathKey(h.path);
      if (seen.has(key)) return false;
      seen.add(key);
      return true;
    });
    emptyScanMessage.value = found.length ? "没有发现新仓库，扫描到的项目均已登记" : "未发现 Git 或 SVN 仓库";
    checkedPaths.value = hits.value.map(h => h.path);
    scanned.value = true;
  } catch (e) {
    if (isCurrent(id)) window.$message?.error(String(e));
  } finally {
    if (isCurrent(id)) scanning.value = false;
  }
}

async function addChecked() {
  if (!show.value || submitting.value || scanning.value) return;
  const id = session;
  const checked = new Set(checkedPaths.value);
  const candidates = hits.value.filter(h => checked.has(h.path)).map(h => ({
    name: h.name,
    path: h.path,
    vcs: h.vcs as "git" | "svn",
    group: group.value ?? "",
    alias: "",
    color: "",
    auto_update: false,
  }));
  if (!candidates.length) return;
  saving.value = true;
  try {
    const { added, duplicates } = await projectStore.addProjects(candidates);
    if (!isCurrent(id)) return;
    const summary = `已添加 ${added} 个项目，跳过重复 ${duplicates} 个`;
    if (added) {
      window.$message?.success(summary);
      show.value = false;
    } else {
      window.$message?.info(summary);
      emptyScanMessage.value = "没有发现新仓库，扫描到的项目均已登记";
      hits.value = hits.value.filter(h => !checked.has(h.path));
      checkedPaths.value = [];
    }
  } catch (e) {
    if (isCurrent(id)) window.$message?.error(`批量添加失败，本次未新增项目：${String(e)}`);
  } finally {
    saving.value = false;
  }
}

async function addManual() {
  const p = manualPath.value.trim();
  if (!p || !show.value || submitting.value || scanning.value) return;
  const id = session;
  const selectedGroup = group.value ?? "";
  detecting.value = true;
  try {
    const detected = await api.detectVcs(p);
    if (!isCurrent(id)) return;
    if (!detected) {
      window.$message?.error("该目录不是 git 或 svn 仓库（未找到 .git / .svn）");
      return;
    }
    const name = detected.root.split(/[\\/]/).filter(Boolean).pop() || detected.root;
    saving.value = true;
    let added: boolean;
    try {
      added = await projectStore.addProject({
        name, path: detected.root, vcs: detected.vcs as "git" | "svn",
        group: selectedGroup, alias: "", color: "", auto_update: false,
      });
    } finally {
      saving.value = false;
    }
    if (!isCurrent(id)) return;
    if (added) {
      window.$message?.success(`已添加 ${name}`);
      manualPath.value = "";
      show.value = false;
    } else {
      window.$message?.warning("该项目已在列表中");
    }
  } catch (e) {
    if (isCurrent(id)) window.$message?.error(String(e));
  } finally {
    if (isCurrent(id)) detecting.value = false;
  }
}

const hitColumns = computed(() => [
  { type: "selection" as const },
  {
    title: "名称",
    key: "name",
    width: 180,
    ellipsis: { tooltip: true },
  },
  {
    title: "路径",
    key: "path",
    ellipsis: { tooltip: true },
  },
  {
    title: "类型",
    key: "vcs",
    width: 70,
    render: (row: ScanHit) =>
      row.vcs === "git"
        ? "Git"
        : "SVN",
  },
]);
</script>

<template>
  <n-modal v-model:show="show" @after-leave="!show && emit('close')">
    <n-card
      title="添加项目"
      style="width: 720px"
      :bordered="false"
      closable
      @close="show = false"
    >
      <n-tabs v-model:value="tab" type="segment" size="small">
        <n-tab-pane name="scan" tab="扫描目录">
          <n-space vertical size="large">
            <n-space align="center" :wrap="false" style="width: 100%">
              <n-input
                v-model:value="root"
                placeholder="要扫描的根目录，例如 D:\code"
                style="flex: 1"
              />
              <n-input-number
                v-model:value="depth"
                :min="1"
                :max="8"
                style="width: 130px"
              >
                <template #prefix>深度</template>
              </n-input-number>
              <n-button
                type="primary"
                :loading="scanning"
                :disabled="submitting"
                @click="doScan"
              >
                扫描
              </n-button>
            </n-space>
            <n-data-table
              v-if="scanned && hits.length"
              :columns="hitColumns"
              :data="hits"
              :row-key="(r: ScanHit) => r.path"
              v-model:checked-row-keys="checkedPaths"
              :max-height="320"
              size="small"
            />
            <n-empty v-else-if="scanned" :description="emptyScanMessage" />
            <n-empty
              v-else-if="!scanning"
              description="输入目录后点击扫描，自动发现其中的 git / svn 仓库"
            />
            <n-space v-if="scanned && hits.length" :wrap="false" style="width: 100%" align="center">
              <n-select
                v-model:value="group"
                filterable
                tag
                clearable
                :options="groupOptions"
                placeholder="选择分组（可选，输入名称可新建）"
                style="flex: 1"
              />
              <n-button
                type="primary"
                :disabled="submitting || checkedPaths.length === 0"
                @click="addChecked"
              >
                添加所选（{{ checkedPaths.length }}）
              </n-button>
            </n-space>
          </n-space>
        </n-tab-pane>

        <n-tab-pane name="manual" tab="手动添加">
          <n-space vertical size="large">
            <n-input
              v-model:value="manualPath"
              placeholder="输入仓库的完整路径，例如 D:\code\git\my-project"
              @keyup.enter="addManual"
            />
            <n-select
              v-model:value="group"
              filterable
              tag
              clearable
              :options="groupOptions"
              placeholder="选择分组（可选，输入名称可新建）"
            />
            <n-space justify="end">
              <n-button type="primary" :disabled="submitting || scanning || !manualPath.trim()" @click="addManual">
                添加
              </n-button>
            </n-space>
          </n-space>
        </n-tab-pane>
      </n-tabs>
    </n-card>
  </n-modal>
</template>
