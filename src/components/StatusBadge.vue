<script setup lang="ts">
import { computed } from "vue";
import type { RepoStatus } from "../api";

const props = defineProps<{ status?: RepoStatus | null }>();

const info = computed(() => {
  const s = props.status;
  if (!s) return { text: "未加载", type: "default" as const };
  if (s.error) return { text: "错误", type: "error" as const };
  if (s.conflict_count > 0)
    return { text: `${s.conflict_count} 冲突`, type: "error" as const };
  const n = s.changes.length;
  const parts: string[] = [];
  if (n > 0) parts.push(`${n} 变更`);
  if (s.behind > 0) parts.push(`落后${s.behind}`);
  if (s.ahead > 0) parts.push(`领先${s.ahead}`);
  if (parts.length === 0) return { text: "干净", type: "success" as const };
  return {
    text: parts.join(" · "),
    type: (s.behind > 0 ? "warning" : "info") as "warning" | "info",
  };
});
</script>

<template>
  <n-tag :type="info.type" size="small" :bordered="false" round>
    {{ info.text }}
  </n-tag>
</template>
