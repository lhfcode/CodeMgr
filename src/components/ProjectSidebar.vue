<script setup lang="ts">
/**
 * 左侧栏：搜索、分组项目列表（含批量模式勾选）、项目操作菜单；
 * 折叠时显示图标化精简布局
 */
import { computed, h, ref } from "vue";
import {
  FolderOpenOutline,
  GitNetworkOutline,
  OptionsOutline,
  RefreshOutline,
  SearchOutline,
  TerminalOutline,
  CodeSlashOutline,
  TrashOutline,
  CloudDownloadOutline,
  CheckboxOutline,
  AddOutline,
  ChevronDownOutline,
  ChevronForwardOutline,
  CopyOutline,
  ColorPaletteOutline,
} from "@vicons/ionicons5";
import { NIcon } from "naive-ui";
import { api, type Project, type RepoStatus } from "../api";
import { useProjectStore } from "../stores/projects";
import StatusBadge from "./StatusBadge.vue";

const props = defineProps<{ collapsed?: boolean }>();

const emit = defineEmits<{
  openAdd: [];
  openSettings: [];
  openPalette: [];
  refreshAll: [];
  batchUpdate: [];
  pullProject: [p: Project];
}>();

const projectStore = useProjectStore();

const renderIcon = (icon: any) => () =>
  h(NIcon, null, { default: () => h(icon) });

const COLOR_CHOICES = ["", "#e8622d", "#d03050", "#f0a020", "#18a058", "#2080f0", "#8a2be2"];

const menuOptions = computed(() => {
  const p = menuTarget.value;
  return [
    { label: "立即更新 (pull)", key: "pull", icon: renderIcon(CloudDownloadOutline) },
    { label: "打开目录", key: "explorer", icon: renderIcon(FolderOpenOutline) },
    { label: "VS Code 打开", key: "vscode", icon: renderIcon(CodeSlashOutline) },
    { label: "终端打开", key: "terminal", icon: renderIcon(TerminalOutline) },
    { type: "divider", key: "d1" },
    { label: "复制路径", key: "copyPath", icon: renderIcon(CopyOutline) },
    { label: "复制名称", key: "copyName", icon: renderIcon(CopyOutline) },
    { type: "divider", key: "d2" },
    { label: "设置别名…", key: "alias", icon: renderIcon(OptionsOutline) },
    { label: "设置颜色…", key: "color", icon: renderIcon(ColorPaletteOutline) },
    {
      label: p?.auto_update ? "✓ 自动更新（定时拉取）" : "自动更新（定时拉取）",
      key: "autoUpdate",
    },
    { type: "divider", key: "d3" },
    { label: "设置分组…", key: "group", icon: renderIcon(OptionsOutline) },
    { label: "移除项目", key: "remove", icon: renderIcon(TrashOutline) },
  ];
});

const menuX = ref(0);
const menuY = ref(0);
const menuShow = ref(false);
const menuTarget = ref<Project | null>(null);

const aliasEditShow = ref(false);
const aliasEditValue = ref("");
const aliasEditPath = ref("");
const colorPickShow = ref(false);
const colorPickPath = ref("");

const groupEditShow = ref(false);
const groupEditValue = ref<string | null>(null);
const groupEditPath = ref("");

/** 已有分组选项：供分组下拉选择（可输入新建） */
const groupOptions = computed(() => {
  const set = new Set<string>();
  for (const p of projectStore.projects) {
    if (p.group) set.add(p.group);
  }
  return Array.from(set)
    .sort((a, b) => a.localeCompare(b))
    .map((g) => ({ label: g, value: g }));
});

const removeConfirmShow = ref(false);
const removeTarget = ref<Project | null>(null);

/** 折叠态状态点的颜色 */
function statusDotColor(s?: RepoStatus): string {
  if (!s) return "#c2c2cc";
  if (s.error) return "#909399";
  if (s.conflict_count > 0) return "#d03050";
  if (s.changes.length > 0) return "#f0a020";
  if (s.behind > 0) return "#2080f0";
  return "#18a058";
}

function onProjectClick(p: Project) {
  if (projectStore.batchMode) {
    projectStore.checkedPaths = projectStore.checkedPaths.includes(p.path)
      ? projectStore.checkedPaths.filter((c) => c !== p.path)
      : [...projectStore.checkedPaths, p.path];
  } else {
    projectStore.select(p.path);
  }
}

function onContextMenu(e: MouseEvent, p: Project) {
  e.preventDefault();
  menuTarget.value = p;
  menuX.value = e.clientX;
  menuY.value = e.clientY;
  menuShow.value = true;
}

function onMenuSelect(key: string) {
  menuShow.value = false;
  const p = menuTarget.value;
  if (!p) return;
  switch (key) {
    case "pull":
      emit("pullProject", p);
      break;
    case "explorer":
    case "vscode":
    case "terminal":
      api.openIn(p.path, key).catch((e) => window.$message?.error(String(e)));
      break;
    case "copyPath":
      navigator.clipboard
        .writeText(p.path)
        .then(() => window.$message?.success("路径已复制"))
        .catch((e) => window.$message?.error(String(e)));
      break;
    case "copyName":
      navigator.clipboard
        .writeText(p.alias || p.name)
        .then(() => window.$message?.success("名称已复制"))
        .catch((e) => window.$message?.error(String(e)));
      break;
    case "alias":
      aliasEditPath.value = p.path;
      aliasEditValue.value = p.alias;
      aliasEditShow.value = true;
      break;
    case "color":
      colorPickPath.value = p.path;
      colorPickShow.value = true;
      break;
    case "autoUpdate": {
      const enabled = !p.auto_update;
      projectStore.setMeta(p.path, { auto_update: enabled })
        .then(saved => { if (saved) window.$message?.success(enabled ? "已开启自动更新（按设置页的间隔定时拉取）" : "已关闭自动更新"); })
        .catch(e => window.$message?.error(String(e)));
      break;
    }
    case "group":
      groupEditPath.value = p.path;
      groupEditValue.value = p.group || null;
      groupEditShow.value = true;
      break;
    case "remove":
      removeTarget.value = p;
      removeConfirmShow.value = true;
      break;
  }
}

async function saveAlias() {
  try {
    await projectStore.setMeta(aliasEditPath.value, {
      alias: aliasEditValue.value.trim(),
    });
    aliasEditShow.value = false;
    window.$message?.success("别名已更新");
  } catch (e) { window.$message?.error(String(e)); }
}

async function pickColor(color: string) {
  try {
    await projectStore.setMeta(colorPickPath.value, { color });
    colorPickShow.value = false;
  } catch (e) { window.$message?.error(String(e)); }
}

async function saveGroup() {
  try {
    await projectStore.setGroup(
      groupEditPath.value,
      (groupEditValue.value ?? "").trim(),
    );
    groupEditShow.value = false;
    window.$message?.success("分组已更新");
  } catch (e) { window.$message?.error(String(e)); }
}

async function doRemove() {
  try {
    if (removeTarget.value) {
      await projectStore.removeProject(removeTarget.value.path);
      removeTarget.value = null;
    }
    removeConfirmShow.value = false;
  } catch (e) { window.$message?.error(String(e)); }
}

/** 分组展开状态（缺省为展开；自渲染以保证分组变化时列表即时刷新） */
const expandedGroups = ref<Record<string, boolean>>({});

function isExpanded(group: string): boolean {
  return expandedGroups.value[group] ?? true;
}

function toggleGroup(group: string) {
  expandedGroups.value = {
    ...expandedGroups.value,
    [group]: !(expandedGroups.value[group] ?? true),
  };
}
</script>

<template>
  <!-- 折叠态：图标化精简布局 -->
  <div v-if="collapsed" class="sidebar mini">
    <n-space vertical size="small" align="center">
      <n-button
        quaternary
        circle
        size="small"
        :type="projectStore.batchMode ? 'primary' : 'default'"
        title="批量模式"
        @click="projectStore.batchMode = !projectStore.batchMode"
      >
        <template #icon><n-icon :component="CheckboxOutline" /></template>
      </n-button>
      <n-button
        quaternary
        circle
        size="small"
        title="刷新全部状态"
        @click="emit('refreshAll')"
      >
        <template #icon><n-icon :component="RefreshOutline" /></template>
      </n-button>
    </n-space>

    <div class="mini-list">
      <n-tooltip v-for="p in projectStore.filteredProjects" :key="p.path" placement="right">
        <template #trigger>
          <div
            class="mini-item"
            :class="{
              active: projectStore.selectedPath === p.path,
              checked: projectStore.checkedPaths.includes(p.path),
            }"
            @click="onProjectClick(p)"
            @contextmenu="onContextMenu($event, p)"
          >
            <n-icon
              :component="p.vcs === 'git' ? GitNetworkOutline : FolderOpenOutline"
              :color="p.vcs === 'git' ? '#e8622d' : '#3a8ee6'"
              size="16"
            />
            <span
              class="mini-dot"
              :style="{ background: statusDotColor(projectStore.statuses[p.path]) }"
            />
          </div>
        </template>
        {{ p.name }}
      </n-tooltip>
      <div v-if="projectStore.filteredProjects.length === 0" class="mini-empty">…</div>
    </div>

    <n-space vertical size="small" align="center">
      <n-button
        v-if="projectStore.batchMode && projectStore.batchSelection.length > 0"
        type="primary"
        circle
        size="small"
        :title="`更新所选（${projectStore.batchSelection.length}）`"
        @click="emit('batchUpdate')"
      >
        <template #icon><n-icon :component="CloudDownloadOutline" /></template>
      </n-button>
      <n-button type="primary" circle size="small" title="添加项目" @click="emit('openAdd')">
        <template #icon><n-icon :component="AddOutline" /></template>
      </n-button>
      <n-button circle size="small" title="设置" @click="emit('openSettings')">
        <template #icon><n-icon :component="OptionsOutline" /></template>
      </n-button>
    </n-space>

    <!-- 右键菜单 / 分组 / 移除弹窗（折叠态共用） -->
    <n-dropdown
      trigger="manual"
      :show="menuShow"
      :options="menuOptions"
      :x="menuX"
      :y="menuY"
      placement="bottom-start"
      @select="onMenuSelect"
      @clickoutside="menuShow = false"
    />
    <n-modal v-model:show="groupEditShow">
      <n-card title="设置分组" style="width: 420px" :bordered="false">
        <n-select
          v-model:value="groupEditValue"
          filterable
          tag
          clearable
          :options="groupOptions"
          placeholder="选择已有分组，或输入名称新建（留空为默认分组）"
        />
        <template #footer>
          <n-space justify="end">
            <n-button @click="groupEditShow = false">取消</n-button>
            <n-button type="primary" @click="saveGroup">保存</n-button>
          </n-space>
        </template>
      </n-card>
    </n-modal>
    <n-modal v-model:show="removeConfirmShow">
      <n-card title="移除项目" style="width: 440px" :bordered="false">
        <span>
          确定从列表中移除「{{ removeTarget?.name }}」吗？（不会删除磁盘上的文件）
        </span>
        <template #footer>
          <n-space justify="end">
            <n-button @click="removeConfirmShow = false">取消</n-button>
            <n-button type="error" @click="doRemove">移除</n-button>
          </n-space>
        </template>
      </n-card>
    </n-modal>
  </div>

  <!-- 展开态：完整布局 -->
  <div v-else class="sidebar">
    <div class="side-head">
      <n-input v-model:value="projectStore.search" placeholder="搜索项目…" clearable>
        <template #prefix>
          <n-icon :component="SearchOutline" />
        </template>
      </n-input>
      <n-space size="small" style="margin-top: 8px" align="center">
        <n-button
          quaternary
          circle
          size="small"
          title="命令面板 (Ctrl+P)：搜仓库或动作"
          @click="emit('openPalette')"
        >
          <template #icon><n-icon :component="SearchOutline" /></template>
        </n-button>
        <n-checkbox
          v-model:checked="projectStore.batchMode"
          size="small"
        >
          批量模式
        </n-checkbox>
        <n-checkbox
          v-if="projectStore.batchMode"
          size="small"
          :checked="projectStore.allFilteredChecked"
          :indeterminate="projectStore.someFilteredChecked"
          @update:checked="projectStore.toggleFilteredSelection"
        >
          全选当前结果
        </n-checkbox>
        <n-button quaternary circle size="small" title="刷新全部状态" @click="emit('refreshAll')">
          <template #icon><n-icon :component="RefreshOutline" /></template>
        </n-button>
      </n-space>
    </div>

    <div class="side-list">
      <template v-if="projectStore.filteredProjects.length === 0">
        <n-empty
          description="还没有项目"
          style="margin-top: 60px"
          size="small"
        >
          <template #extra>
            <n-button size="small" type="primary" @click="emit('openAdd')">
              添加项目
            </n-button>
          </template>
        </n-empty>
      </template>

      <template v-for="[group, items] in projectStore.groups" :key="group">
        <div class="group-head" @click="toggleGroup(group)">
          <n-icon
            :component="isExpanded(group) ? ChevronDownOutline : ChevronForwardOutline"
            size="13"
            class="group-chevron"
          />
          <span class="group-name">{{ group }}</span>
          <span class="group-count">（{{ items.length }}）</span>
        </div>
        <template v-if="isExpanded(group)">
          <div
            v-for="p in items"
            :key="p.path"
            class="proj-item"
            :class="{ active: projectStore.selectedPath === p.path }"
            @click="onProjectClick(p)"
            @contextmenu="onContextMenu($event, p)"
          >
            <n-checkbox
              v-if="projectStore.batchMode"
              size="small"
              style="margin-right: 6px"
              :checked="projectStore.checkedPaths.includes(p.path)"
              @click.stop
              @update:checked="
                (v: boolean) =>
                  (projectStore.checkedPaths = v
                    ? [...projectStore.checkedPaths, p.path]
                    : projectStore.checkedPaths.filter((c) => c !== p.path))
              "
            />
            <span
              v-if="p.color"
              class="proj-dot"
              :style="{ background: p.color }"
            />
            <n-icon
              :component="p.vcs === 'git' ? GitNetworkOutline : FolderOpenOutline"
              :color="p.vcs === 'git' ? '#e8622d' : '#3a8ee6'"
              size="14"
              style="flex: none"
            />
            <span
              class="proj-name"
              :title="p.alias ? `别名：${p.alias}（原名 ${p.name}）` : p.path"
            >
              {{ projectStore.displayName(p) }}
            </span>
            <n-icon
              v-if="p.auto_update"
              :component="CloudDownloadOutline"
              size="12"
              color="#18a058"
              title="已开启定时自动更新"
              style="flex: none"
            />
            <StatusBadge :status="projectStore.statuses[p.path]" />
          </div>
        </template>
      </template>
    </div>

    <div class="side-foot">
      <n-space size="small" :wrap="false" style="width: 100%">
        <n-button
          v-if="projectStore.batchMode"
          type="primary"
          block
          :disabled="projectStore.batchSelection.length === 0"
          @click="emit('batchUpdate')"
        >
          更新所选（{{ projectStore.batchSelection.length }}）
        </n-button>
        <n-button v-else type="primary" block @click="emit('openAdd')">
          添加项目
        </n-button>
        <n-button circle @click="emit('openSettings')" title="设置">
          <template #icon><n-icon :component="OptionsOutline" /></template>
        </n-button>
      </n-space>
    </div>

    <!-- 右键菜单 -->
    <n-dropdown
      trigger="manual"
      :show="menuShow"
      :options="menuOptions"
      :x="menuX"
      :y="menuY"
      placement="bottom-start"
      @select="onMenuSelect"
      @clickoutside="menuShow = false"
    />

    <!-- 分组编辑 -->
    <n-modal v-model:show="groupEditShow">
      <n-card title="设置分组" style="width: 420px" :bordered="false">
        <n-select
          v-model:value="groupEditValue"
          filterable
          tag
          clearable
          :options="groupOptions"
          placeholder="选择已有分组，或输入名称新建（留空为默认分组）"
        />
        <template #footer>
          <n-space justify="end">
            <n-button @click="groupEditShow = false">取消</n-button>
            <n-button type="primary" @click="saveGroup">保存</n-button>
          </n-space>
        </template>
      </n-card>
    </n-modal>

    <!-- 移除确认 -->
    <n-modal v-model:show="removeConfirmShow">
      <n-card
        title="移除项目"
        style="width: 440px"
        :bordered="false"
      >
        <span>
          确定从列表中移除「{{ removeTarget?.name }}」吗？（不会删除磁盘上的文件）
        </span>
        <template #footer>
          <n-space justify="end">
            <n-button @click="removeConfirmShow = false">取消</n-button>
            <n-button type="error" @click="doRemove">移除</n-button>
          </n-space>
        </template>
      </n-card>
    </n-modal>
  </div>

  <!-- 别名 / 颜色弹窗（模板根部，折叠/展开态共用） -->
  <n-modal v-model:show="aliasEditShow">
    <n-card title="设置别名" style="width: 420px" :bordered="false">
      <n-input
        v-model:value="aliasEditValue"
        placeholder="输入显示别名，留空为原名"
        @keyup.enter="saveAlias"
      />
      <template #footer>
        <n-space justify="end">
          <n-button @click="aliasEditShow = false">取消</n-button>
          <n-button type="primary" @click="saveAlias">保存</n-button>
        </n-space>
      </template>
    </n-card>
  </n-modal>
  <n-modal v-model:show="colorPickShow">
    <n-card title="设置颜色标记" style="width: 360px" :bordered="false">
      <div class="color-grid">
        <button
          v-for="c in COLOR_CHOICES"
          :key="c"
          class="color-cell"
          :style="c ? { background: c } : { border: '1px dashed #ccc' }"
          :title="c ? '设为该色' : '清除标记'"
          @click="pickColor(c)"
        >
          {{ c ? "" : "无" }}
        </button>
      </div>
    </n-card>
  </n-modal>
</template>

<style scoped>
.sidebar {
  height: 100%;
  display: flex;
  flex-direction: column;
  padding: 12px 10px 10px;
  box-sizing: border-box;
}
.side-head {
  flex: none;
}
.side-list {
  flex: 1;
  overflow: auto;
  margin-top: 10px;
  min-height: 0;
}
.side-foot {
  flex: none;
  padding-top: 10px;
  border-top: 1px solid rgba(128, 128, 128, 0.15);
}
.group-head {
  display: flex;
  align-items: center;
  gap: 4px;
  padding: 6px 8px 4px;
  cursor: pointer;
  user-select: none;
  border-radius: 5px;
}
.group-head:hover {
  background: rgba(128, 128, 128, 0.08);
}
.group-chevron {
  color: #999;
  flex: none;
}
.group-name {
  font-weight: 600;
  font-size: 13px;
}
.group-count {
  color: #999;
  font-size: 12px;
  margin-left: 4px;
}
.proj-item {
  display: flex;
  align-items: center;
  gap: 6px;
  padding: 6px 8px;
  border-radius: 6px;
  cursor: pointer;
  user-select: none;
}
.proj-item:hover {
  background: rgba(128, 128, 128, 0.1);
}
.proj-item.active {
  background: rgba(0, 120, 212, 0.12);
}
.proj-name {
  flex: 1;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  font-size: 13px;
}
.proj-dot {
  width: 8px;
  height: 8px;
  border-radius: 50%;
  flex: none;
}
.color-grid {
  display: grid;
  grid-template-columns: repeat(7, 40px);
  gap: 8px;
  justify-content: center;
  padding: 8px 0;
}
.color-cell {
  width: 40px;
  height: 32px;
  border-radius: 6px;
  cursor: pointer;
  border: none;
  color: #999;
  font-size: 12px;
}
.color-cell:hover {
  transform: scale(1.08);
}

/* 折叠态 */
.sidebar.mini {
  padding: 12px 8px 10px;
  align-items: center;
}
.mini-list {
  flex: 1;
  overflow: auto;
  margin: 10px 0;
  min-height: 0;
  width: 100%;
  display: flex;
  flex-direction: column;
  align-items: center;
  gap: 4px;
}
.mini-item {
  width: 40px;
  height: 34px;
  display: flex;
  align-items: center;
  justify-content: center;
  gap: 3px;
  border-radius: 6px;
  cursor: pointer;
  user-select: none;
}
.mini-item:hover {
  background: rgba(128, 128, 128, 0.12);
}
.mini-item.active {
  background: rgba(0, 120, 212, 0.15);
}
.mini-item.checked {
  background: rgba(0, 120, 212, 0.08);
  outline: 1px solid rgba(0, 120, 212, 0.45);
}
.mini-dot {
  width: 7px;
  height: 7px;
  border-radius: 50%;
  flex: none;
}
.mini-empty {
  color: #999;
  margin-top: 20px;
  font-size: 14px;
}
</style>
