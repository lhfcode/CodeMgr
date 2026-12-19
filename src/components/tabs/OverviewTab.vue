<script setup lang="ts">
/**
 * 概览页：分支信息、变更统计、快捷操作、上次更新时间、诊断入口
 */
import { computed, ref } from "vue";
import { api, type Project } from "../../api";
import { useProjectStore } from "../../stores/projects";
import DiagnosisDialog from "../DiagnosisDialog.vue";

const props = defineProps<{ project: Project }>();
const emit = defineEmits<{ goto: [tab: string] }>();

const projectStore = useProjectStore();
const checking = ref(false);
const diagShow = ref(false);

const status = computed(() => projectStore.statuses[props.project.path]);

// 绝对本地时间不依赖定时刷新，长时间停留在页面也不会显示过期的“刚刚”。
const timeFormat = new Intl.DateTimeFormat(undefined, { dateStyle: "short", timeStyle: "medium" });
const lastFetchedText = computed(() => {
  const ts = status.value?.last_fetched;
  if (ts == null) return null;
  const date = new Date(ts);
  return Number.isNaN(date.getTime()) ? null : timeFormat.format(date);
});

const counts = computed(() => {
  const s = status.value;
  const map: Record<string, number> = {};
  for (const c of s?.changes ?? []) map[c.status] = (map[c.status] ?? 0) + 1;
  return map;
});

const statusNameMap: Record<string, string> = {
  modified: "修改",
  added: "新增",
  deleted: "删除",
  renamed: "重命名",
  copied: "复制",
  replaced: "替换",
  untracked: "未跟踪",
  conflict: "冲突",
  missing: "缺失",
};

async function checkRemote() {
  checking.value = true;
  try {
    const r = await api.checkRemoteSvn(props.project.path);
    window.$message?.info(r.output || "已是最新");
  } catch (e) {
    window.$message?.error(String(e));
  } finally {
    checking.value = false;
  }
}
</script>

<template>
  <div class="overview">
    <n-alert v-if="status?.error" type="error" :bordered="false" style="margin-bottom: 12px">
      {{ status.error }}
    </n-alert>

    <n-descriptions :column="2" label-placement="left" size="small" bordered>
      <n-descriptions-item label="VCS 类型">
        {{ project.vcs === "git" ? "Git" : "SVN" }}
      </n-descriptions-item>
      <n-descriptions-item label="分支 / 版本">
        {{ status?.branch || "—" }}
      </n-descriptions-item>
      <n-descriptions-item v-if="project.vcs === 'git'" label="与远程差异">
        <n-space size="small">
          <n-tag v-if="status && status.ahead > 0" size="small" type="info" round>
            领先 {{ status.ahead }}
          </n-tag>
          <n-tag v-if="status && status.behind > 0" size="small" type="warning" round>
            落后 {{ status.behind }}
          </n-tag>
          <span v-if="status && status.ahead === 0 && status.behind === 0">无</span>
        </n-space>
      </n-descriptions-item>
      <n-descriptions-item label="工作区状态">
        <n-tag
          v-if="status && !status.error"
          size="small"
          :type="status.clean ? 'success' : status.conflict_count > 0 ? 'error' : 'warning'"
          round
        >
          {{ status.clean ? "干净" : status.conflict_count > 0 ? `${status.conflict_count} 冲突待处理` : "有变更" }}
        </n-tag>
        <span v-else>{{ status?.error ? "状态未知" : "尚未读取" }}</span>
      </n-descriptions-item>
      <n-descriptions-item label="上次拉取">
        <span v-if="status?.last_fetched_error" class="record-warning">更新时间读取失败：{{ status.last_fetched_error }}</span>
        <span v-else-if="lastFetchedText">{{ lastFetchedText }}</span>
        <span v-else style="color: #bbb">无记录</span>
      </n-descriptions-item>
    </n-descriptions>

    <div class="stat-grid">
      <div
        v-for="(n, k) in counts"
        :key="k"
        class="stat-card"
        :class="{ danger: k === 'conflict' }"
        @click="emit('goto', k === 'conflict' ? 'conflict' : 'changes')"
      >
        <div class="num">{{ n }}</div>
        <div class="label">{{ statusNameMap[k] ?? k }}</div>
      </div>
      <div v-if="status?.clean && !status.error && Object.keys(counts).length === 0" class="clean-tip">
        ✅ 工作区干净，没有待处理的变更
      </div>
    </div>

    <n-space style="margin-top: 14px">
      <n-button v-if="project.vcs === 'svn'" size="small" :loading="checking" @click="checkRemote">
        检查远端更新（较慢）
      </n-button>
      <n-button size="small" @click="diagShow = true">
        仓库诊断
      </n-button>
    </n-space>

    <DiagnosisDialog v-model:show="diagShow" :project="project" />
  </div>
</template>

<style scoped>
.record-warning { color: #a65b00; overflow-wrap: anywhere; }
.overview {
  padding: 4px 2px;
}
.stat-grid {
  display: flex;
  gap: 12px;
  margin-top: 14px;
  flex-wrap: wrap;
}
.stat-card {
  min-width: 90px;
  padding: 12px 16px;
  border-radius: 8px;
  background: rgba(0, 120, 212, 0.07);
  text-align: center;
  cursor: pointer;
}
.stat-card:hover {
  background: rgba(0, 120, 212, 0.14);
}
.stat-card.danger {
  background: rgba(203, 36, 49, 0.08);
}
.stat-card.danger:hover {
  background: rgba(203, 36, 49, 0.15);
}
.stat-card .num {
  font-size: 22px;
  font-weight: 700;
}
.stat-card .label {
  font-size: 12px;
  color: #777;
  margin-top: 2px;
}
.clean-tip {
  color: #52a352;
  font-size: 13px;
  padding: 8px 0;
}
</style>
