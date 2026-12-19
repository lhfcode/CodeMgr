<script setup lang="ts">
/**
 * 批量更新对话框：
 * 1) 预判阶段：git merge-tree 干跑预测每个仓库的冲突文件数
 * 2) 执行阶段：逐个 pull / svn update，实时显示结果
 * 3) 汇总视图：完整输出报告
 */
import { computed, ref, watch } from "vue";
import { api, type Project } from "../api";
import { useProjectStore } from "../stores/projects";

const props = defineProps<{ projects: Project[] }>();
const show = defineModel<boolean>("show", { required: true });

const projectStore = useProjectStore();
const running = ref(false);
const finished = ref(false);
/** 预判阶段进行中 */
const predicting = ref(false);
/** path -> 预测冲突文件数（-1 = 未知/无法预判） */
const predictions = ref<Record<string, number>>({});
/** 用户在预判后确认执行的仓库 */
const pending = ref<Project[]>([]);

interface RowResult {
  name: string;
  ok: boolean | null;
  output: string;
  hasConflict: boolean;
}
const results = ref<RowResult[]>([]);
/** 汇总视图开关 */
const showSummary = ref(false);
const allOutput = computed(() =>
  results.value
    .map((r) => `── ${r.name} ${r.ok ? "成功" : "失败"} ──\n${r.output || "（无输出）"}`)
    .join("\n\n"),
);

const busy = computed(() => predicting.value || running.value);
// 父级也可直接关闭弹窗；旧轮次的 IPC 返回时不能覆盖新一轮预判。
let round = 0;
watch(show, (visible) => {
  if (visible) {
    void prepare();
  } else {
    round++;
    predicting.value = false;
  }
}, { immediate: true });

/** 阶段一：预测各仓库 pull 的冲突文件数 */
async function prepare() {
  if (busy.value || !show.value) return;
  const current = ++round;
  finished.value = false;
  predicting.value = true;
  pending.value = [...props.projects];
  predictions.value = {};
  results.value = [];
  showSummary.value = false;

  // 有限并发预判
  const queue = [...props.projects];
  const worker = async () => {
    while (current === round && queue.length > 0) {
      const p = queue.shift()!;
      try {
        const files = await api.predictPullConflicts(p.path, p.vcs);
        if (current === round) predictions.value[p.path] = files?.length ?? -1;
      } catch {
        if (current === round) predictions.value[p.path] = -1;
      }
    }
  };
  await Promise.all([worker(), worker(), worker()]);
  if (current === round) predicting.value = false;
}

async function run() {
  if (!show.value || busy.value || finished.value || !pending.value.length) return;
  running.value = true;
  finished.value = false;
  const targets = pending.value;
  results.value = targets.map((p) => ({
    name: p.name,
    ok: null,
    output: "",
    hasConflict: false,
  }));
  for (let i = 0; i < targets.length; i++) {
    const p = targets[i];
    try {
      const r = await api.pull(p.path, p.vcs);
      results.value[i] = {
        ...results.value[i],
        ok: r.ok,
        output: r.record_warning ? `${r.output}\n更新时间未保存：${r.record_warning}` : r.output,
        hasConflict: r.has_conflict,
      };
      // 写入自动/手动更新日志
      await api
        .appendAutoLog({
          time: new Date().toISOString(),
          kind: "manual",
          project: p.name,
          path: p.path,
          ok: r.ok,
          has_conflict: r.has_conflict,
          summary: r.output.slice(0, 200),
        })
        .catch(e => {
          results.value[i].output += `\n更新日志未保存：${String(e)}`;
          window.$message?.warning(`${p.name} 的更新日志未保存：${String(e)}`);
        });
    } catch (e) {
      results.value[i] = {
        ...results.value[i],
        ok: false,
        output: String(e),
        hasConflict: false,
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
  <n-modal v-model:show="show" :mask-closable="!busy" :close-on-esc="!busy">
    <n-card
      title="批量更新"
      style="width: 800px"
      :bordered="false"
      :closable="!busy"
      @close="show = false"
    >
      <!-- 预判阶段 -->
      <template v-if="predicting">
        <n-spin :show="predicting">
          <div style="padding: 20px 0">
            正在预判各仓库更新可能产生的冲突（git merge-tree 干跑）…
            <n-progress
              type="line"
              :percentage="
                Math.round(
                  (Object.keys(predictions).length / Math.max(1, props.projects.length)) * 100,
                )
              "
              :show-indicator="false"
              style="margin-top: 12px"
            />
          </div>
        </n-spin>
      </template>

      <!-- 预判完成：确认执行 -->
      <template v-else-if="!running && !finished">
        <n-alert type="info" :bordered="false" style="margin-bottom: 10px">
          勾选要更新的仓库。Git 预判基于本地已有的上游记录，不会刷新远端；实际拉取结果可能不同。
        </n-alert>
        <div class="pred-list">
          <div v-for="p in props.projects" :key="p.path" class="pred-row">
            <n-checkbox
              :checked="pending.some((x) => x.path === p.path)"
              @update:checked="
                (v: boolean) =>
                  (pending = v
                    ? [...pending, p]
                    : pending.filter((x) => x.path !== p.path))
              "
            >
              {{ p.name }}
            </n-checkbox>
            <n-tag
              v-if="p.vcs !== 'git'"
              size="small"
              round
              :bordered="false"
            >
              svn 无法预判
            </n-tag>
            <n-tag
              v-else-if="predictions[p.path] !== undefined && predictions[p.path] >= 0"
              size="small"
              round
              :type="predictions[p.path] > 0 ? 'error' : 'success'"
            >
              {{ predictions[p.path] > 0 ? `预计 ${predictions[p.path]} 个冲突文件` : "预计无冲突" }}
            </n-tag>
            <n-tag v-else size="small" round :bordered="false">无法预判</n-tag>
          </div>
        </div>
      </template>

      <!-- 执行阶段 / 完成 -->
      <template v-else>
        <n-spin :show="running">
          <n-alert
            v-if="finished"
            :type="summary.conflicts > 0 ? 'warning' : 'success'"
            :bordered="false"
            style="margin-bottom: 10px"
          >
            完成：成功 {{ summary.ok }}，失败 {{ summary.fail }}
            <template v-if="summary.conflicts > 0">
              ，{{ summary.conflicts }} 个项目出现冲突（可在「冲突」页处理）
            </template>
          </n-alert>

          <n-space size="small" style="margin-bottom: 8px" v-if="finished">
            <n-button size="tiny" :type="showSummary ? 'default' : 'primary'" @click="showSummary = false">
              分项结果
            </n-button>
            <n-button size="tiny" :type="showSummary ? 'primary' : 'default'" @click="showSummary = true">
              输出汇总
            </n-button>
          </n-space>

          <pre v-if="showSummary && finished" class="op-output">{{ allOutput }}</pre>

          <n-collapse v-else-if="results.length > 0">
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
                    r.ok === null
                      ? 'default'
                      : r.ok
                        ? r.hasConflict
                          ? 'warning'
                          : 'success'
                        : 'error'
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
      </template>

      <template #footer>
        <n-space justify="end">
          <n-button v-if="!running && !predicting && !finished" type="primary" :disabled="pending.length === 0" @click="run">
            执行更新（{{ pending.length }}）
          </n-button>
          <n-button v-if="finished && !running" @click="prepare">重新预判</n-button>
          <n-button type="primary" :disabled="running || predicting" @click="show = false">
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
  max-height: 260px;
  overflow: auto;
  background: #fafafa;
  padding: 8px 10px;
  border-radius: 4px;
}
.pred-list {
  max-height: 340px;
  overflow: auto;
  display: flex;
  flex-direction: column;
  gap: 4px;
}
.pred-row {
  display: flex;
  align-items: center;
  justify-content: space-between;
  padding: 5px 8px;
  border-radius: 5px;
}
.pred-row:hover {
  background: rgba(128, 128, 128, 0.08);
}
</style>
