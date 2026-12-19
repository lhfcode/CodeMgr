<script setup lang="ts">
/**
 * 历史页：提交 / 更新记录列表
 */
import { ref, watch } from "vue";
import { api, type LogEntry, type Project } from "../../api";

const props = defineProps<{ project: Project }>();

const entries = ref<LogEntry[]>([]);
const loading = ref(false);
const error = ref<string | null>(null);
const limit = ref(50);

watch(
  [() => props.project.path, () => props.project.vcs, limit],
  async ([path, vcs, count], _, onCleanup) => {
    // 换项目、换条数或卸载后，即使旧请求晚到，也不能再写页面状态。
    let active = true;
    onCleanup(() => { active = false; });
    entries.value = [];
    error.value = null;
    loading.value = true;
    try {
      const result = await api.getLog(path, vcs, count);
      if (active) entries.value = result;
    } catch (e) {
      if (active) error.value = String(e);
    } finally {
      if (active) loading.value = false;
    }
  },
  { immediate: true },
);
</script>

<template>
  <div class="history">
    <n-space align="center" size="small" style="margin-bottom: 10px">
      <span class="hint">最近记录：</span>
      <n-select
        v-model:value="limit"
        size="small"
        style="width: 110px"
        :options="[
          { label: '20 条', value: 20 },
          { label: '50 条', value: 50 },
          { label: '100 条', value: 100 },
          { label: '200 条', value: 200 },
        ]"
      />
    </n-space>

    <n-alert v-if="error" type="error" :bordered="false">{{ error }}</n-alert>

    <n-spin :show="loading">
      <n-empty
        v-if="!loading && entries.length === 0 && !error"
        description="暂无历史记录"
        style="margin-top: 40px"
      />
      <div v-else class="log-list">
        <div v-for="e in entries" :key="e.hash + e.date" class="log-item">
          <div class="log-line1">
            <n-tag size="tiny" :bordered="false" type="info">{{ e.hash }}</n-tag>
            <span class="author">{{ e.author }}</span>
            <span class="date">{{ e.date }}</span>
          </div>
          <div class="msg">{{ e.message }}</div>
        </div>
      </div>
    </n-spin>
  </div>
</template>

<style scoped>
.hint {
  color: #888;
  font-size: 13px;
}
.log-list {
  max-height: calc(100vh - 320px);
  overflow: auto;
}
.log-item {
  padding: 8px 10px;
  border-bottom: 1px solid rgba(128, 128, 128, 0.12);
}
.log-line1 {
  display: flex;
  align-items: center;
  gap: 8px;
}
.author {
  font-size: 12.5px;
  color: #555;
}
.date {
  font-size: 12px;
  color: #999;
}
.msg {
  margin-top: 3px;
  font-size: 13px;
}
</style>
