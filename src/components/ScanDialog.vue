<script setup lang="ts">
/**
 * 添加项目对话框：手动添加单个目录 或 批量扫描目录发现仓库
 */
import { computed, ref } from "vue";
import { api, type ScanHit } from "../api";
import { useProjectStore } from "../stores/projects";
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

async function doScan() {
  scanning.value = true;
  hits.value = [];
  scanned.value = false;
  try {
    const found = await api.scanRepositories(root.value, depth.value || 1);
    // 排除已添加的项目
    const existing = new Set(projectStore.projects.map((p) => p.path));
    hits.value = found.filter((h) => !existing.has(h.path));
    checkedPaths.value = hits.value.map((h) => h.path);
    scanned.value = true;
  } catch (e) {
    window.$message?.error(String(e));
  } finally {
    scanning.value = false;
  }
}

async function addChecked() {
  let added = 0;
  for (const h of hits.value) {
    if (!checkedPaths.value.includes(h.path)) continue;
    const ok = await projectStore.addProject({
      name: h.name,
      path: h.path,
      vcs: h.vcs as "git" | "svn",
      group: group.value ?? "",
      alias: "",
      color: "",
      auto_update: false,
    });
    if (ok) added++;
  }
  if (added > 0) {
    window.$message?.success(`已添加 ${added} 个项目`);
    show.value = false;
  } else {
    window.$message?.info("没有新项目被添加");
  }
}

async function addManual() {
  const p = manualPath.value.trim();
  if (!p) return;
  try {
    const detected = await api.detectVcs(p);
    if (!detected) {
      window.$message?.error("该目录不是 git 或 svn 仓库（未找到 .git / .svn）");
      return;
    }
    // 用向上定位到的仓库根登记
    const name =
      detected.root.split(/[\\/]/).filter(Boolean).pop() || detected.root;
    const ok = await projectStore.addProject({
      name,
      path: detected.root,
      vcs: detected.vcs as "git" | "svn",
      group: group.value ?? "",
      alias: "",
      color: "",
      auto_update: false,
    });
    if (ok) {
      window.$message?.success(`已添加 ${name}`);
      manualPath.value = "";
      show.value = false;
    } else {
      window.$message?.warning("该项目已在列表中");
    }
  } catch (e) {
    window.$message?.error(String(e));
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
  <n-modal v-model:show="show" @after-leave="emit('close')">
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
                @click="doScan"
              >
                扫描
              </n-button>
            </n-space>
            <n-data-table
              v-if="scanned"
              :columns="hitColumns"
              :data="hits"
              :row-key="(r: ScanHit) => r.path"
              v-model:checked-row-keys="checkedPaths"
              :max-height="320"
              size="small"
            />
            <n-empty
              v-else-if="!scanning"
              description="输入目录后点击扫描，自动发现其中的 git / svn 仓库"
            />
            <n-space v-if="scanned" :wrap="false" style="width: 100%" align="center">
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
                :disabled="checkedPaths.length === 0"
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
              <n-button type="primary" :disabled="!manualPath.trim()" @click="addManual">
                添加
              </n-button>
            </n-space>
          </n-space>
        </n-tab-pane>
      </n-tabs>
    </n-card>
  </n-modal>
</template>
