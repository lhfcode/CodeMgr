<script setup lang="ts">
/**
 * 提交对话框：git 暂存+提交(+可选推送)；svn 提交（自动处理未版本控制文件）
 */
import { computed, ref, watch } from "vue";
import { api, type Project } from "../api";

const props = defineProps<{
  project: Project;
  files: string[];
  untrackedFiles: string[];
}>();
const emit = defineEmits<{ done: [ok: boolean, output: string] }>();

const show = defineModel<boolean>("show", { default: false });

const message = ref("");
const doPush = ref(true);
const running = ref(false);

const isGit = computed(() => props.project.vcs === "git");

watch(show, (v) => {
  if (v) {
    message.value = "";
    running.value = false;
  }
});

const canCommit = computed(
  () => message.value.trim().length > 0 && props.files.length > 0 && !running.value,
);

async function run() {
  running.value = true;
  try {
    const result = await api.commit(
      props.project.path,
      props.project.vcs,
      message.value.trim(),
      props.files,
    );
    let output = result.output;
    if (isGit.value && doPush.value) {
      try {
        const pr = await api.push(props.project.path, props.project.vcs);
        output += "\n\n── push ──\n" + pr.output;
      } catch (e) {
        output += "\n\n── push 失败 ──\n" + String(e);
        window.$message?.error("提交成功，但推送失败");
        emit("done", false, output);
        show.value = false;
        return;
      }
    }
    window.$message?.success("提交完成");
    emit("done", true, output);
    show.value = false;
  } catch (e) {
    window.$message?.error(String(e));
    emit("done", false, String(e));
  } finally {
    running.value = false;
  }
}
</script>

<template>
  <n-modal v-model:show="show">
    <n-card
      :title="`提交到 ${project.name}`"
      style="width: 620px"
      :bordered="false"
      closable
      @close="show = false"
    >
      <n-space vertical size="large">
        <n-alert type="info" :bordered="false">
          将提交 {{ files.length }} 个文件
          <template v-if="untrackedFiles.length > 0">
            （其中 {{ untrackedFiles.length }} 个未跟踪文件将自动
            {{ isGit ? "git add" : "svn add" }}）
          </template>
          <template v-if="isGit"> · 提交前自动暂存所选文件</template>
        </n-alert>
        <n-input
          v-model:value="message"
          type="textarea"
          placeholder="提交信息（必填）"
          :autosize="{ minRows: 4, maxRows: 10 }"
        />
        <n-checkbox v-if="isGit" v-model:checked="doPush">
          提交后推送到远程（push）
        </n-checkbox>
      </n-space>
      <template #footer>
        <n-space justify="end">
          <n-button @click="show = false">取消</n-button>
          <n-button type="primary" :disabled="!canCommit" :loading="running" @click="run">
            提交
          </n-button>
        </n-space>
      </template>
    </n-card>
  </n-modal>
</template>
