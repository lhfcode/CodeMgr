<script setup lang="ts">
/**
 * 设置对话框：工具路径、扫描深度、自动刷新
 */
import { reactive, ref, watch } from "vue";
import { api, type AppSettings } from "../api";
import { useSettingsStore } from "../stores/settings";

const settingsStore = useSettingsStore();
const show = defineModel<boolean>("show", { default: false });

const form = reactive<AppSettings>({
  svn_path: null,
  vscode_path: null,
  scan_depth: 3,
  auto_refresh_secs: 0,
});
const saving = ref(false);

watch(show, (v) => {
  if (v) Object.assign(form, JSON.parse(JSON.stringify(settingsStore.settings)));
});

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

function detect() {
  api
    .detectTools()
    .then((t) => {
      if (t.svn_path && !form.svn_path) form.svn_path = t.svn_path;
      if (t.vscode_path && !form.vscode_path) form.vscode_path = t.vscode_path;
      window.$message?.success("已自动探测（未填写的项将被填充）");
    })
    .catch((e) => window.$message?.error(String(e)));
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
            placeholder="留空则自动探测，例如 D:\r\MicrosoftVSCode\Code.exe"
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
      </n-form>
      <template #footer>
        <n-space justify="space-between">
          <n-button @click="detect">自动探测工具路径</n-button>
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
