<script setup lang="ts">
/**
 * 冲突页：左侧冲突文件列表，右侧冲突块解决视图
 */
import { computed, ref, watch } from "vue";
import { type Project } from "../../api";
import { useProjectStore } from "../../stores/projects";
import ConflictViewer from "../ConflictViewer.vue";

const props = defineProps<{ project: Project }>();
const emit = defineEmits<{ refreshed: [] }>();

const projectStore = useProjectStore();
const selectedFile = ref<string | null>(null);

const status = computed(() => projectStore.statuses[props.project.path]);
const conflictFiles = computed(() =>
  (status.value?.changes ?? []).filter((c) => c.conflict),
);

watch(
  () => props.project.path,
  () => (selectedFile.value = null),
);

function onResolved() {
  projectStore.refreshStatus(props.project.path);
  emit("refreshed");
}
</script>

<template>
  <div class="conflict-tab">
    <n-empty
      v-if="conflictFiles.length === 0"
      description="没有冲突文件 🎉"
      style="margin-top: 60px"
    />
    <div v-else class="conflict-layout">
      <div class="file-col">
        <div
          v-for="f in conflictFiles"
          :key="f.path"
          class="cf-item"
          :class="{ active: selectedFile === f.path }"
          @click="selectedFile = f.path"
        >
          {{ f.path }}
        </div>
      </div>
      <div class="viewer-col">
        <ConflictViewer
          v-if="selectedFile"
          :project="project"
          :file="selectedFile"
          @resolved="onResolved"
        />
        <n-empty
          v-else
          description="选择左侧冲突文件查看详情"
          style="margin-top: 60px"
        />
      </div>
    </div>
  </div>
</template>

<style scoped>
.conflict-tab {
  height: 100%;
  box-sizing: border-box;
}
.conflict-layout {
  height: 100%;
  display: grid;
  grid-template-columns: 280px 1fr;
  gap: 12px;
  min-height: 0;
}
.file-col {
  overflow: auto;
  border: 1px solid rgba(128, 128, 128, 0.18);
  border-radius: 6px;
  padding: 4px;
}
.cf-item {
  padding: 7px 10px;
  border-radius: 5px;
  cursor: pointer;
  font-size: 12.5px;
  font-family: Consolas, monospace;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.cf-item:hover {
  background: rgba(128, 128, 128, 0.08);
}
.cf-item.active {
  background: rgba(203, 36, 49, 0.12);
}
.viewer-col {
  min-width: 0;
  min-height: 0;
  display: flex;
  flex-direction: column;
}
</style>
