<script lang="ts">
import type { CommitResult, Vcs } from "../api";
export interface CommitOutcome {
  path: string;
  vcs: Vcs;
  files: string[];
  result: CommitResult;
  push: "not-attempted" | "pushed" | "unconfirmed";
  current: boolean;
}
</script>
<script setup lang="ts">
import { computed, onScopeDispose, ref, watch } from "vue";
import { api, type Project } from "../api";

const props = defineProps<{
  project: Project;
  files: string[];
  untrackedFiles: string[];
  blocked: boolean;
  onDone: (outcome: CommitOutcome) => void;
}>();
const show = defineModel<boolean>("show", { default: false });
const message = ref("");
const doPush = ref(true);
const running = ref(false);
const isGit = computed(() => props.project.vcs === "git");
let generation = 0;
onScopeDispose(() => { generation++; });
watch([() => props.project.path, () => props.project.vcs], () => {
  generation++;
  message.value = "";
  doPush.value = true;
  running.value = false;
  show.value = false;
}, { flush: "sync" });
watch(show, v => { if (v) message.value = ""; });
const canCommit = computed(() => show.value && !props.blocked && !running.value &&
  message.value.trim().length > 0 && props.files.length > 0);

async function run() {
  if (!canCommit.value) return;
  const { path, vcs } = props.project;
  const files = [...props.files];
  const pushRequested = vcs === "git" && doPush.value;
  const done = props.onDone;
  const token = generation;
  const current = () => token === generation && props.project.path === path && props.project.vcs === vcs;
  running.value = true;
  let result: CommitResult;
  let push: CommitOutcome["push"] = "not-attempted";
  try {
    try {
      result = await api.commit(path, vcs, message.value.trim(), files);
    } catch (e) {
      result = { ok: false, has_conflict: false, output: String(e) };
    }
    if (result.ok && pushRequested && current()) {
      push = "unconfirmed";
      let failure = "";
      try {
        const pushed = await api.push(path, vcs);
        if (pushed.ok) push = "pushed";
        else failure = pushed.output;
      } catch (e) { failure = String(e); }
      if (current() && push === "unconfirmed") {
        window.$message?.error("已提交，推送未确认；请检查远程状态。" + failure);
      }
    }
    if (current()) {
      if (!result.ok) window.$message?.error(result.output || "提交失败");
      else if (push !== "unconfirmed") window.$message?.success(push === "pushed" ? "已提交并推送" : "提交完成");
      if (result.ok) show.value = false;
    }
    done({ path, vcs, files, result, push, current: current() });
  } finally {
    if (current()) running.value = false;
  }
}
</script>

<template>
  <n-modal v-model:show="show" :mask-closable="!running" :close-on-esc="!running">
    <n-card
      :title="`提交到 ${project.name}`"
      style="width: 620px"
      :bordered="false"
      :closable="!running"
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
          :disabled="running"
          type="textarea"
          placeholder="提交信息（必填）"
          :autosize="{ minRows: 4, maxRows: 10 }"
        />
        <n-checkbox v-if="isGit" v-model:checked="doPush" :disabled="running">
          提交后推送到远程（push）
        </n-checkbox>
      </n-space>
      <template #footer>
        <n-space justify="end">
          <n-button :disabled="running" @click="show = false">取消</n-button>
          <n-button type="primary" :disabled="!canCommit" :loading="running" @click="run">
            提交
          </n-button>
        </n-space>
      </template>
    </n-card>
  </n-modal>
</template>
