<script setup lang="ts">
/**
 * 仓库诊断弹窗：体积 / 最近提交 / 不活跃分支 / 重名分支
 */
import { ref, watch } from "vue";
import { api, type Diagnosis, type Project } from "../api";

const props = defineProps<{ project: Project }>();
const show = defineModel<boolean>("show", { default: false });

const loading = ref(false);
const result = ref<Diagnosis | null>(null);

const revision = ref(0);
watch([show, () => props.project.path, () => props.project.vcs, revision], async ([visible, path, vcs], _, onCleanup) => {
  let current = true;
  onCleanup(() => { current = false; });
  loading.value = visible;
  result.value = null;
  if (!visible) return;
  try {
    const data = await api.diagnose(path, vcs);
    if (current) result.value = data;
  } catch (e) {
    if (current) window.$message?.error(String(e));
  } finally {
    if (current) loading.value = false;
  }
}, { immediate: true });
</script>

<template>
  <n-modal v-model:show="show">
    <n-card
      :title="`仓库诊断 — ${project.name}`"
      style="width: 620px"
      :bordered="false"
      closable
      @close="show = false"
    >
      <n-spin :show="loading">
        <template v-if="result">
          <n-descriptions :column="2" label-placement="left" size="small" bordered>
            <n-descriptions-item label="仓库体积">
              {{ result.size_mb.toFixed(2) }} MB
            </n-descriptions-item>
            <n-descriptions-item label="最近提交">
              {{ result.last_commit_date || "—" }}
            </n-descriptions-item>
            <n-descriptions-item v-if="project.vcs === 'git'" label="不活跃分支">
              <n-tag
                size="small"
                round
                :type="result.inactive_branches.length > 0 ? 'warning' : 'success'"
              >
                {{ result.inactive_branches.length }} 个（&gt;90 天）
              </n-tag>
            </n-descriptions-item>
            <n-descriptions-item v-if="project.vcs === 'git'" label="本地/远程重名分支">
              <n-tag
                size="small"
                round
                :type="result.duplicate_branches.length > 0 ? 'warning' : 'success'"
              >
                {{ result.duplicate_branches.length }} 个
              </n-tag>
            </n-descriptions-item>
          </n-descriptions>

          <n-alert v-if="project.vcs === 'svn'" type="info" :bordered="false" style="margin-top: 16px">
            SVN 仅检查仓库体积和最近提交；分支分析仅支持 Git。
          </n-alert>
          <template v-if="project.vcs === 'git' && result.inactive_branches.length > 0">
            <div class="section-title">不活跃本地分支（超过 90 天未提交）</div>
            <div v-for="b in result.inactive_branches" :key="b.name" class="diag-line">
              <span class="diag-name">{{ b.name }}</span>
              <span class="diag-date">{{ b.last_commit }}</span>
            </div>
          </template>

          <template v-if="project.vcs === 'git' && result.duplicate_branches.length > 0">
            <div class="section-title">本地与远程重名分支（本地与 origin/ 同名）</div>
            <div v-for="b in result.duplicate_branches" :key="b" class="diag-line">
              <span class="diag-name">{{ b }}</span>
            </div>
          </template>

          <n-empty
            v-if="
              project.vcs === 'git' && result.inactive_branches.length === 0 &&
              result.duplicate_branches.length === 0
            "
            description="分支状态良好，没有发现异常 🎉"
            size="small"
            style="margin-top: 16px"
          />
        </template>
      </n-spin>
      <template #footer>
        <n-space justify="end">
          <n-button :disabled="loading" @click="revision++">重新诊断</n-button>
          <n-button type="primary" @click="show = false">关闭</n-button>
        </n-space>
      </template>
    </n-card>
  </n-modal>
</template>

<style scoped>
.section-title {
  margin: 14px 0 6px;
  font-weight: 600;
  font-size: 13px;
}
.diag-line {
  display: flex;
  justify-content: space-between;
  padding: 4px 8px;
  border-bottom: 1px dashed rgba(128, 128, 128, 0.15);
  font-size: 12.5px;
}
.diag-name {
  font-family: Consolas, monospace;
}
.diag-date {
  color: #999;
}
</style>
