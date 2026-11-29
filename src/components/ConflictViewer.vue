<script setup lang="ts">
/**
 * 冲突文件查看与解决：逐块选择保留本地/传入/两者
 */
import { computed, reactive, ref, watch } from "vue";
import { api, type BlockChoice, type ConflictFile, type Project } from "../api";

const props = defineProps<{ project: Project; file: string }>();
const emit = defineEmits<{ resolved: [] }>();

const conflict = ref<ConflictFile | null>(null);
const loading = ref(false);
const message = ref<{ type: "success" | "error" | "info"; text: string } | null>(
  null,
);

// 每个冲突块的选择：start_line -> "ours"|"theirs"|"both"
const choices = reactive<Record<number, string>>({});

async function load() {
  loading.value = true;
  message.value = null;
  try {
    conflict.value = await api.getConflict(props.project.path, props.file);
    for (const k of Object.keys(choices)) delete choices[Number(k)];
    for (const b of conflict.value.blocks) choices[b.start_line] = "ours";
  } catch (e) {
    conflict.value = { path: props.file, blocks: [] };
    message.value = { type: "error", text: String(e) };
  } finally {
    loading.value = false;
  }
}

watch(
  () => [props.project.path, props.file],
  () => load(),
  { immediate: true },
);

const blockCount = computed(() => conflict.value?.blocks.length ?? 0);
const allChosen = computed(
  () => conflict.value?.blocks.every((b) => choices[b.start_line]) ?? false,
);

function setAll(v: string) {
  for (const b of conflict.value?.blocks ?? []) choices[b.start_line] = v;
}

const resolving = ref(false);

async function resolveAndMark() {
  if (!conflict.value) return;
  resolving.value = true;
  message.value = null;
  try {
    const resolutions: BlockChoice[] = conflict.value.blocks.map((b) => ({
      start_line: b.start_line,
      choice: (choices[b.start_line] as BlockChoice["choice"]) || "ours",
    }));
    await api.resolveBlocks(props.project.path, props.file, resolutions);
    await api.markResolved(
      props.project.path,
      props.project.vcs,
      [props.file],
    );
    message.value = { type: "success", text: "已解决并标记" };
    emit("resolved");
  } catch (e) {
    message.value = { type: "error", text: String(e) };
  } finally {
    resolving.value = false;
  }
}

async function openInEditor() {
  try {
    await api.openIn(props.project.path, "vscode");
  } catch (e) {
    message.value = { type: "error", text: String(e) };
  }
}
</script>

<template>
  <div class="conflict-viewer">
    <n-spin :show="loading">
      <n-alert
        v-if="message"
        :type="message.type"
        closable
        @close="message = null"
        style="margin-bottom: 10px"
      >
        {{ message.text }}
      </n-alert>

      <n-empty
        v-if="conflict && blockCount === 0 && !loading"
        description="未检测到冲突标记（<<<<<<< >>>>>>>），可能需要手动编辑解决"
        style="padding: 40px 0"
      >
        <template #extra>
          <n-space>
            <n-button size="small" @click="openInEditor">用 VS Code 打开</n-button>
          </n-space>
        </template>
      </n-empty>

      <template v-if="blockCount > 0">
        <div class="toolbar">
          <n-space size="small" align="center">
            <span class="hint">共 {{ blockCount }} 处冲突：</span>
            <n-button size="tiny" @click="setAll('ours')">全部保留本地</n-button>
            <n-button size="tiny" @click="setAll('theirs')">全部保留传入</n-button>
          </n-space>
        </div>

        <div v-for="b in conflict!.blocks" :key="b.start_line" class="block">
          <div class="block-head">
            <span>冲突 @ 行 {{ b.start_line }} - {{ b.end_line }}</span>
            <n-radio-group
              v-model:value="choices[b.start_line]"
              size="small"
            >
              <n-radio-button value="ours">保留本地</n-radio-button>
              <n-radio-button value="theirs">保留传入</n-radio-button>
              <n-radio-button value="both">两者都保留</n-radio-button>
            </n-radio-group>
          </div>
          <div class="block-body">
            <div class="side ours">
              <div class="side-title">本地 ({{ b.ours.length }} 行)</div>
              <pre>{{ b.ours.join("\n") }}</pre>
            </div>
            <div class="side theirs">
              <div class="side-title">传入 ({{ b.theirs.length }} 行)</div>
              <pre>{{ b.theirs.join("\n") }}</pre>
            </div>
          </div>
        </div>

        <div class="actions">
          <n-button
            type="primary"
            :disabled="!allChosen"
            :loading="resolving"
            @click="resolveAndMark"
          >
            写入并标记已解决
          </n-button>
          <n-button @click="openInEditor">用 VS Code 手动编辑</n-button>
        </div>
      </template>
    </n-spin>
  </div>
</template>

<style scoped>
.conflict-viewer {
  height: 100%;
  overflow: auto;
  padding: 4px 2px;
}
.toolbar {
  margin-bottom: 8px;
}
.hint {
  color: #888;
  font-size: 13px;
}
.block {
  border: 1px solid #ffd3d6;
  border-radius: 6px;
  margin-bottom: 12px;
  overflow: hidden;
}
.block-head {
  display: flex;
  justify-content: space-between;
  align-items: center;
  padding: 6px 10px;
  background: #fff1f2;
  font-size: 12.5px;
  color: #b91c1c;
}
.block-body {
  display: grid;
  grid-template-columns: 1fr 1fr;
  gap: 0;
}
.side {
  min-width: 0;
}
.side:first-child {
  border-right: 1px dashed #f0d0d3;
}
.side-title {
  padding: 4px 10px;
  font-size: 12px;
  color: #666;
  background: #fafafa;
  border-bottom: 1px solid #f0f0f0;
}
.side pre {
  margin: 0;
  padding: 8px 10px;
  font-family: "Cascadia Code", Consolas, monospace;
  font-size: 12.5px;
  line-height: 1.55;
  white-space: pre-wrap;
  word-break: break-all;
  min-height: 20px;
}
.actions {
  margin-top: 4px;
  display: flex;
  gap: 10px;
}
</style>
