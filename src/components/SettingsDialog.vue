<script setup lang="ts">
/**
 * 设置对话框：工具路径、扫描深度、自动刷新、关于与更新
 */
import { onMounted, reactive, ref, watch } from "vue";
import { getVersion } from "@tauri-apps/api/app";
import { api, type AppSettings, type UpdateLogEntry } from "../api";
import { useSettingsStore } from "../stores/settings";
import { checkNewVersion, displayVersion } from "../version";

const settingsStore = useSettingsStore();
const show = defineModel<boolean>("show", { default: false });

const form = reactive<AppSettings>({
  svn_path: null,
  vscode_path: null,
  scan_depth: 3,
  auto_refresh_secs: 0,
  auto_check_update: true,
  auto_update_interval_mins: 0,
});
const saving = ref(false);
const autoLog = ref<UpdateLogEntry[]>([]);

const logError = ref("");
const detecting = ref(false);
let dialogGeneration = 0;
const localTime = new Intl.DateTimeFormat(undefined, { dateStyle: "short", timeStyle: "medium" });
function logTime(iso: string) {
  const date = new Date(iso);
  return Number.isNaN(date.getTime()) ? "未知时间" : localTime.format(date);
}

// 关于与更新
const appVersion = ref("");
const dataPath = ref("");
const dataMode = ref<"portable" | "default">("default");
const checking = ref(false);
const updateResult = ref<{ hasUpdate: boolean; latest: string; url: string } | null>(
  null,
);

onMounted(async () => {
  appVersion.value = displayVersion(await getVersion());
  try {
    const info = await api.getDataInfo();
    dataPath.value = info.path;
    dataMode.value = info.mode;
  } catch {
    // 忽略
  }
});

watch(show, async (visible, _, onCleanup) => {
  dialogGeneration++;
  detecting.value = false;
  checking.value = false;
  updateResult.value = null;
  if (!visible) return;
  Object.assign(form, settingsStore.settings);
  let current = true;
  onCleanup(() => { current = false; });
  autoLog.value = [];
  logError.value = "";
  try {
    const rows = await api.getAutoLog();
    if (current) autoLog.value = rows.slice(0, 10);
  } catch (e) {
    if (current) logError.value = String(e);
  }
}, { immediate: true });

async function save() {
  saving.value = true;
  try {
    await settingsStore.save({ ...form });
    window.$message?.success("设置已保存");
    show.value = false;
  } catch (e) {
    window.$message?.error(String(e));
  } finally {
    saving.value = false;
  }
}

async function detect() {
  if (detecting.value) return;
  const generation = dialogGeneration;
  detecting.value = true;
  try {
    const tools = await api.detectTools();
    if (!show.value || generation !== dialogGeneration) return;
    if (tools.svn_path && !form.svn_path) form.svn_path = tools.svn_path;
    if (tools.vscode_path && !form.vscode_path) form.vscode_path = tools.vscode_path;
    window.$message?.info(tools.svn_path || tools.vscode_path ? "已重新探测，手动填写的路径保留不变" : "未找到工具，请手动填写路径");
  } catch (e) {
    if (generation === dialogGeneration) window.$message?.error(String(e));
  } finally {
    if (generation === dialogGeneration) detecting.value = false;
  }
}

async function checkUpdate() {
  if (checking.value || !show.value) return;
  const session = dialogGeneration;
  checking.value = true;
  updateResult.value = null;
  try {
    const r = await checkNewVersion();
    if (!show.value || session !== dialogGeneration) return;
    updateResult.value = r;
    if (r.hasUpdate) window.$message?.success(`发现新版本 ${r.latest}`);
    else window.$message?.info(`当前已是最新版本 ${r.current}`);
  } catch (e) {
    if (show.value && session === dialogGeneration) window.$message?.error(e instanceof Error ? e.message : String(e));
  } finally {
    if (session === dialogGeneration) checking.value = false;
  }
}

function openDownload() {
  if (updateResult.value) {
    // 用自建命令（与「浏览器」按钮同路径），opener 插件实测无反应
    api
      .openExternal(updateResult.value.url)
      .catch((e) => window.$message?.error(String(e)));
  }
}
</script>

<template>
  <n-modal v-model:show="show">
    <n-card
      title="设置"
      style="width: 560px"
      :bordered="false"
      closable
      @close="show = false"
    >
      <n-form label-placement="left" label-width="110">
        <n-form-item label="svn.exe 路径">
          <n-input
            v-model:value="form.svn_path"
            placeholder="留空则自动探测，例如 C:\Program Files\TortoiseSVN\bin\svn.exe"
            clearable
          />
        </n-form-item>
        <n-form-item label="VS Code 路径">
          <n-input
            v-model:value="form.vscode_path"
            placeholder="留空则自动探测，安装版通常在 AppData 或 Program Files 下"
            clearable
          />
        </n-form-item>
        <n-form-item label="默认扫描深度">
          <n-input-number v-model:value="form.scan_depth" :min="1" :max="8" />
        </n-form-item>
        <n-form-item label="自动刷新状态">
          <n-select
            v-model:value="form.auto_refresh_secs"
            :options="[
              { label: '关闭', value: 0 },
              { label: '每 30 秒', value: 30 },
              { label: '每 1 分钟', value: 60 },
              { label: '每 5 分钟', value: 300 },
            ]"
          />
        </n-form-item>
        <n-form-item label="自动检查更新">
          <n-checkbox v-model:checked="form.auto_check_update">
            启动时自动检查新版本
          </n-checkbox>
        </n-form-item>
        <n-form-item label="定时自动拉取">
          <n-select
            v-model:value="form.auto_update_interval_mins"
            :options="[
              { label: '关闭', value: 0 },
              { label: '每 30 分钟', value: 30 },
              { label: '每 1 小时', value: 60 },
              { label: '每 2 小时', value: 120 },
              { label: '每 4 小时', value: 240 },
            ]"
          />
        </n-form-item>
        <n-form-item label=" ">
          <span style="color: #999; font-size: 12px">
            仅对开启了「自动更新」的仓库生效（右键仓库 → 自动更新）
          </span>
        </n-form-item>
      </n-form>

      <n-divider style="margin: 8px 0 14px" />
      <div class="about-section">
        <div class="about-row">
          <span class="about-label">当前版本</span>
          <span>{{ appVersion || "—" }}</span>
        </div>
        <div class="about-row">
          <span class="about-label">数据目录</span>
          <n-space size="small" align="center" :wrap="false">
            <n-tag size="small" round :bordered="false" :type="dataMode === 'portable' ? 'warning' : 'default'">
              {{ dataMode === "portable" ? "便携模式" : "标准模式" }}
            </n-tag>
            <span class="data-path">{{ dataPath || "—" }}</span>
          </n-space>
        </div>
        <div class="about-row">
          <span class="about-label">检查更新</span>
          <n-space size="small" align="center" :wrap="false">
            <n-button size="small" :loading="checking" @click="checkUpdate">
              检查更新
            </n-button>
            <n-button
              v-if="updateResult?.hasUpdate"
              size="small"
              type="primary"
              @click="openDownload"
            >
              前往下载 {{ updateResult.latest }}
            </n-button>
          </n-space>
        </div>
        <n-alert v-if="logError" type="error">无法读取更新记录：{{ logError }}</n-alert>
        <div v-if="autoLog.length > 0" class="about-row" style="align-items: flex-start">
          <span class="about-label">最近更新记录</span>
          <div class="auto-log">
            <div v-for="(l, i) in autoLog" :key="i" class="auto-log-line">
              <span :class="l.ok ? 'ok' : 'fail'">{{ l.ok ? "✓" : "✗" }}</span>
              {{ l.project }} · {{ logTime(l.time) }}
              <span v-if="l.has_conflict" style="color: #d03050">（冲突）</span>
            </div>
          </div>
        </div>
      </div>

      <template #footer>
        <n-space justify="space-between">
          <n-button :loading="detecting" :disabled="detecting" @click="detect">重新探测工具路径</n-button>
          <n-space>
            <n-button @click="show = false">取消</n-button>
            <n-button type="primary" :loading="saving" @click="save">
              保存
            </n-button>
          </n-space>
        </n-space>
      </template>
    </n-card>
  </n-modal>
</template>

<style scoped>
.about-section {
  display: flex;
  flex-direction: column;
  gap: 8px;
}
.about-row {
  display: flex;
  align-items: center;
  gap: 10px;
  font-size: 13px;
}
.about-label {
  width: 110px;
  flex: none;
  text-align: right;
  color: #888;
}
.data-path {
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  max-width: 320px;
  color: #666;
}
.auto-log {
  max-height: 110px;
  overflow: auto;
  font-size: 12px;
  color: #666;
  flex: 1;
}
.auto-log-line {
  padding: 2px 0;
}
.auto-log-line .ok {
  color: #18a058;
}
.auto-log-line .fail {
  color: #d03050;
}
</style>
