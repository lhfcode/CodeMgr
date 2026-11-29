<script setup lang="ts">
/**
 * 批量更新对话框：逐个项目执行 pull / svn update，实时显示结果
 */
import { computed, ref, watch } from "vue";
import { api, type Project } from "../api";
import { useProjectStore } from "../stores/projects";

const props = defineProps<{ projects: Project[] }>();
const show = defineModel<boolean>("show", { default: false });

const projectStore = useProjectStore();
const running = ref(false);
const finished = ref(false);

interface RowResult {
  name: string;
  ok: boolean | null;
  output: string;
  hasConflict: boolean;
  expanded: boolean;
}
const results = ref<RowResult[]>([]);

watch(show, async (v) => {
  if (v && props.projects.length > 0 && !running.value) {
    await run();
  }
});

async function run() {
  running.value = true;
  finished.value = false;
  results.value = props.projects.map((p) => ({
    name: p.name,
    ok: null,
    output: "",
    hasConflict: false,
    expanded: false,
  }));
  for (let i = 0; i < props.projects.length; i++) {
    const p = props.projects[i];
    try {
      const r = await api.pull(p.path, p.vcs);
      results.value[i] = {
        ...results.value[i],
        ok: r.ok,
        output: r.output,
        hasConflict: r.has_conflict,
        expanded: !r.ok,
      };
    } catch (e) {
      results.value[i] = {
        ...results.value[i],
        ok: false,
        output: String(e),
        hasConflict: false,
        expanded: true,
      };
    }
    projectStore.refreshStatus(p.path);
  }
  running.value = false;
  finished.value = true;
}

const summary = computed(() => {
  const ok = results.value.filter((r) => r.ok === true).length;
  const fail = results.value.filter((r) => r.ok === false).length;
  const conflicts = results.value.filter((r) => r.hasConflict).length;
  return { ok, fail, conflicts };
});
</script>

<template>
  <n-modal v-model:show="show">
    <n-card
      title="批量更新"
      style="width: 760px"
      :bordered="false"
      :closable="!running"
      @close="show = false"
    >
      <n-space vertical size="medium">
        <n-spin :show="running">
          <n-alert
            v-if="finished"
            :type="summary.conflicts > 0 ? 'warning' : 'success'"
            :bordered="false"
          >
            完成：成功 {{ summary.ok }}，失败 {{ summary.fail }}
            <template v-if="summary.conflicts > 0">
              ，{{ summary.conflicts }} 个项目出现冲突（可在"冲突"页处理）
            </template>
          </n-alert>

          <n-collapse v-if="results.length > 0">
            <n-collapse-item
              v-for="(r, i) in results"
              :key="i"
              :title="`${r.name} — ${
                r.ok === null ? '进行中…' : r.ok ? (r.hasConflict ? '有冲突' : '成功') : '失败'
              }`"
              :name="i"
            >
              <template #header-extra>
                <n-tag
                  size="small"
                  :type="
                    r.ok === null ? 'default' : r.ok ? (r.hasConflict ? 'warning' : 'success') : 'error'
                  "
                  round
                >
                  {{ r.ok === null ? "…" : r.hasConflict && r.ok ? "冲突" : r.ok ? "成功" : "失败" }}
                </n-tag>
              </template>
              <pre class="op-output">{{ r.output || "（无输出）" }}</pre>
            </n-collapse-item>
          </n-collapse>
          <n-empty v-else-if="!running" description="暂无任务" />
        </n-spin>
      </n-space>
      <template #footer>
        <n-space justify="end">
          <n-button v-if="!running" @click="run">重新执行</n-button>
          <n-button
            type="primary"
            :disabled="running"
            @click="show = false"
          >
            关闭
          </n-button>
        </n-space>
      </template>
    </n-card>
  </n-modal>
</template>

<style scoped>
.op-output {
  margin: 0;
  font-family: Consolas, monospace;
  font-size: 12px;
  white-space: pre-wrap;
  word-break: break-all;
  max-height: 220px;
  overflow: auto;
  background: #fafafa;
  padding: 8px 10px;
  border-radius: 4px;
}
</style>
