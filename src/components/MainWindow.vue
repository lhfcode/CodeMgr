<script setup lang="ts">
/**
 * 主窗口内容：左侧项目列表 + 右侧详情（概览/变更/冲突/历史）
 * 在 NMessageProvider 内部渲染，负责把 message API 暴露到 window.$message
 */
import { computed, onMounted, onUnmounted, ref, watch } from "vue";
import { useMessage } from "naive-ui";
import {
  CodeSlashOutline,
  FolderOpenOutline,
  RefreshOutline,
  TerminalOutline,
  CloudDownloadOutline,
  GlobeOutline,
} from "@vicons/ionicons5";
import { api, type Project } from "../api";
import { useProjectStore } from "../stores/projects";
import { useSettingsStore } from "../stores/settings";
import { checkNewVersion } from "../version";
import ProjectSidebar from "./ProjectSidebar.vue";
import StatusBadge from "./StatusBadge.vue";
import ScanDialog from "./ScanDialog.vue";
import SettingsDialog from "./SettingsDialog.vue";
import BatchUpdateDialog from "./BatchUpdateDialog.vue";
import OverviewTab from "./tabs/OverviewTab.vue";
import ChangesTab from "./tabs/ChangesTab.vue";
import ConflictTab from "./tabs/ConflictTab.vue";
import HistoryTab from "./tabs/HistoryTab.vue";

const message = useMessage();
// 供所有子组件（对话框等）以 window.$message 方式调用
window.$message = message;

const projectStore = useProjectStore();
const settingsStore = useSettingsStore();

const activeTab = ref("overview");
const addShow = ref(false);
const settingsShow = ref(false);
const batchShow = ref(false);
const batchTargets = ref<Project[]>([]);

const refreshing = ref(false);
const siderCollapsed = ref(false);
let autoTimer: number | null = null;

onMounted(async () => {
  await Promise.all([projectStore.load(), settingsStore.load()]);
  await projectStore.refreshAll();
  setupAutoRefresh();
  setupUpdateCheck();
});

/** 启动后 5 秒静默检查一次更新（可在设置中关闭） */
function setupUpdateCheck() {
  if (!settingsStore.settings.auto_check_update) return;
  setTimeout(async () => {
    const r = await checkNewVersion();
    if (r?.hasUpdate) {
      message.info(`发现新版本 v${r.latest}，可在「设置」中前往下载`);
    }
  }, 5000);
}

function setupAutoRefresh() {
  if (autoTimer) {
    clearInterval(autoTimer);
    autoTimer = null;
  }
  const secs = settingsStore.settings.auto_refresh_secs;
  if (secs > 0) {
    autoTimer = window.setInterval(
      () => projectStore.refreshAll(),
      secs * 1000,
    );
  }
}

// 设置变化后重建定时器
watch(
  () => settingsStore.settings.auto_refresh_secs,
  () => setupAutoRefresh(),
);

onUnmounted(() => {
  if (autoTimer) clearInterval(autoTimer);
});

async function refreshAll() {
  refreshing.value = true;
  await projectStore.refreshAll();
  refreshing.value = false;
}

const project = computed(() => projectStore.selectedProject);
const status = computed(() =>
  project.value ? projectStore.statuses[project.value.path] : null,
);
const remoteUrl = computed(() =>
  project.value ? projectStore.remoteUrls[project.value.path] || "" : "",
);

function openRemote() {
  const p = project.value;
  if (!p) return;
  api
    .openRepoHome(p.path, p.vcs)
    .catch((e) => message.error(String(e)));
}

function openDir() {
  const p = project.value;
  if (!p) return;
  api
    .openIn(p.path, "explorer")
    .catch((e) => message.error(String(e)));
}

async function pullCurrent() {
  const p = project.value;
  if (!p) return;
  try {
    const r = await api.pull(p.path, p.vcs);
    if (r.has_conflict) {
      message.warning("更新完成，但出现冲突，请到冲突页处理");
      activeTab.value = "conflict";
    } else if (r.ok) {
      message.success("更新完成");
    } else {
      message.error("更新失败");
    }
  } catch (e) {
    message.error(String(e));
  } finally {
    projectStore.refreshStatus(p.path);
  }
}

function startBatchUpdate() {
  batchTargets.value = projectStore.projects.filter((p) =>
    projectStore.checkedPaths.includes(p.path),
  );
  batchShow.value = true;
}

function onPullOne(p: Project) {
  api
    .pull(p.path, p.vcs)
    .then((r) => {
      if (r.has_conflict) message.warning(`${p.name} 更新出现冲突`);
      else if (r.ok) message.success(`${p.name} 更新成功`);
      else message.error(`${p.name} 更新失败`);
    })
    .catch((e) => message.error(String(e)))
    .finally(() => projectStore.refreshStatus(p.path));
}

function gotoConflict() {
  activeTab.value = "conflict";
}
</script>

<template>
  <n-layout has-sider style="height: 100vh">
    <n-layout-sider
      bordered
      :width="288"
      :min-width="240"
      :max-width="420"
      :collapsed-width="64"
      :collapsed="siderCollapsed"
      @update:collapsed="(v: boolean) => (siderCollapsed = v)"
      collapse-mode="width"
      show-trigger="bar"
      style="background: transparent"
    >
      <ProjectSidebar
        :collapsed="siderCollapsed"
        @open-add="addShow = true"
        @open-settings="settingsShow = true"
        @batch-update="startBatchUpdate"
        @pull-project="onPullOne"
      />
    </n-layout-sider>

    <n-layout-content content-style="height: 100%; display: flex; flex-direction: column; overflow: hidden;">
      <template v-if="project">
        <!-- 项目头部 -->
        <div class="proj-header">
          <div class="proj-title">
            <span class="proj-name">{{ project.name }}</span>
            <StatusBadge :status="status" />
            <n-tag size="small" :bordered="false" round>
              {{ project.vcs === "git" ? "Git" : "SVN" }}
            </n-tag>
          </div>
          <div
            class="proj-path"
            title="点击在资源管理器中打开"
            @click="openDir"
          >
            <n-icon :component="FolderOpenOutline" size="12" />
            <span class="proj-path-text">{{ project.path }}</span>
          </div>
          <div
            v-if="remoteUrl"
            class="proj-remote"
            :title="'点击在浏览器打开：' + remoteUrl"
            @click="openRemote"
          >
            <n-icon :component="GlobeOutline" size="12" />
            <span class="proj-remote-text">{{ remoteUrl }}</span>
          </div>
          <div class="proj-actions">
            <n-space size="small">
              <n-button size="small" :loading="refreshing" @click="refreshAll">
                <template #icon><n-icon :component="RefreshOutline" /></template>
                刷新
              </n-button>
              <n-button size="small" type="primary" @click="pullCurrent">
                <template #icon><n-icon :component="CloudDownloadOutline" /></template>
                更新 ({{ project.vcs === "git" ? "pull" : "update" }})
              </n-button>
              <n-button
                size="small"
                @click="api.openIn(project.path, 'explorer').catch((e) => message.error(String(e)))"
              >
                <template #icon><n-icon :component="FolderOpenOutline" /></template>
                目录
              </n-button>
              <n-button
                size="small"
                @click="api.openIn(project.path, 'vscode').catch((e) => message.error(String(e)))"
              >
                <template #icon><n-icon :component="CodeSlashOutline" /></template>
                VS Code
              </n-button>
              <n-button
                size="small"
                @click="api.openIn(project.path, 'terminal').catch((e) => message.error(String(e)))"
              >
                <template #icon><n-icon :component="TerminalOutline" /></template>
                终端
              </n-button>
              <n-button
                size="small"
                title="在浏览器中打开仓库页面"
                @click="api.openRepoHome(project.path, project.vcs).catch((e) => message.error(String(e)))"
              >
                <template #icon><n-icon :component="GlobeOutline" /></template>
                浏览器
              </n-button>
            </n-space>
          </div>
        </div>

        <!-- Tab 区域 -->
        <n-tabs
          v-model:value="activeTab"
          type="line"
          size="medium"
          style="flex: 1; min-height: 0; display: flex; flex-direction: column; padding: 0 16px"
          pane-wrapper-style="flex: 1; min-height: 0;"
          pane-style="height: 100%; overflow: hidden;"
        >
          <n-tab-pane name="overview" tab="概览">
            <OverviewTab :project="project" @goto="(t: string) => (activeTab = t)" />
          </n-tab-pane>
          <n-tab-pane name="changes" tab="变更">
            <ChangesTab :project="project" @goto-conflict="gotoConflict" />
          </n-tab-pane>
          <n-tab-pane name="conflict" tab="冲突">
            <ConflictTab :project="project" />
          </n-tab-pane>
          <n-tab-pane name="history" tab="历史">
            <HistoryTab :project="project" />
          </n-tab-pane>
        </n-tabs>
      </template>

      <div v-else class="empty-main">
        <n-empty description="选择左侧项目，或添加新项目" style="margin-top: 120px">
          <template #extra>
            <n-button type="primary" @click="addShow = true">添加项目</n-button>
          </template>
        </n-empty>
      </div>
    </n-layout-content>
  </n-layout>

  <ScanDialog v-model:show="addShow" />
  <SettingsDialog v-model:show="settingsShow" />
  <BatchUpdateDialog v-model:show="batchShow" :projects="batchTargets" />
</template>

<style>
html,
body,
#app {
  height: 100%;
  margin: 0;
  padding: 0;
  font-family: "Segoe UI", "Microsoft YaHei", sans-serif;
  font-size: 14px;
  overflow: hidden;
}
.proj-header {
  flex: none;
  padding: 14px 16px 0;
}
.proj-title {
  display: flex;
  align-items: center;
  gap: 10px;
}
.proj-name {
  font-size: 17px;
  font-weight: 700;
}
.proj-path {
  display: flex;
  align-items: center;
  gap: 4px;
  color: #999;
  font-size: 12px;
  margin-top: 3px;
  cursor: pointer;
  max-width: 100%;
  overflow: hidden;
}
.proj-path:hover {
  color: #2080f0;
}
.proj-path-text {
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.proj-remote {
  display: flex;
  align-items: center;
  gap: 4px;
  color: #999;
  font-size: 12px;
  margin-top: 2px;
  cursor: pointer;
  max-width: 100%;
  overflow: hidden;
}
.proj-remote:hover {
  color: #2080f0;
}
.proj-remote-text {
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.proj-actions {
  margin-top: 10px;
}
.empty-main {
  flex: 1;
  display: flex;
  align-items: flex-start;
  justify-content: center;
}
</style>
