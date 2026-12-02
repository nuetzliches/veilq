<script setup lang="ts">
import { nextTick, ref, watch } from 'vue';
import type { Finding, Reading } from '@/api';
import ExplainList from '@/components/ExplainList.vue';
import { plural, t } from '@/lib/i18n';
import { describeLocation, entityLabel } from '@/lib/labels';

// The panel beside the output: each finding numbered in the order of the
// report, so a number points at the same place in the input, the output and
// the list. A click on one shows it on both sides (ADR-0036); one the panes
// cannot show says so. The steps to check a redaction (#18, #34) go here
// too, below the findings, ordered by how far data leaves the machine.
// Below them, on request, what veilq read and why it decided (ADR-0034).
const props = defineProps<{
  findings: Finding[];
  hovered: number | null;
  selected: number | null;
  /** Per finding, whether the panes show it. */
  shown: boolean[];
  readings?: Reading[] | null;
  busy?: boolean;
  /** Per finding, whether it can be released by a mark (#34): a box in text. */
  releasable?: boolean[];
  /** Findings put aside to release together (ADR-0082). */
  aside?: number[];
  /** Per finding, the releasable findings of its value, itself among them. */
  same?: number[][];
  /** Findings the learned decider left unfilled by the policy's `[decider] drop` (ADR-0078). */
  dropped?: Finding[];
  /** Per dropped finding, whether a mark can fill it after all. */
  fillable?: boolean[];
}>();
const emit = defineEmits<{
  hover: [index: number | null];
  select: [index: number];
  close: [];
  explain: [];
  release: [index: number];
  putAside: [index: number, shift: boolean];
  putAsideSame: [index: number];
  releaseAside: [];
  discardAside: [];
  fill: [index: number];
}>();

/** A click on a row selects it; with Ctrl (Cmd) or Shift it puts the finding aside instead (ADR-0082). */
function onRow(i: number, e: MouseEvent) {
  if ((e.ctrlKey || e.metaKey || e.shiftKey) && props.releasable?.[i]) {
    emit('putAside', i, e.shiftKey);
    return;
  }
  emit('select', i);
}

/** How many more findings of its value a finding has, to put aside with it. */
function others(i: number): number {
  return (props.same?.[i]?.length ?? 1) - 1;
}

const list = ref<HTMLElement | null>(null);

// A finding selected in a pane or by a key comes into view here too.
watch(
  () => props.selected,
  async (i) => {
    if (i === null) return;
    await nextTick();
    list.value?.children[i]?.scrollIntoView({ block: 'nearest' });
  },
  { immediate: true },
);
</script>

<template>
  <aside class="panel" :aria-label="t('findings.title')">
    <header>
      <h2>{{ t('findings.title') }}</h2>
      <span v-if="!busy" class="count">{{ plural(findings.length, 'output.findingsOne', 'output.findingsOther') }}</span>
      <span class="spacer" />
      <button class="small" :aria-label="t('common.close')" @click="emit('close')">×</button>
    </header>
    <div v-if="aside?.length" class="batch" role="group" :aria-label="t('batch.title')">
      <span>{{ plural(aside.length, 'batch.countOne', 'batch.countOther') }}</span>
      <span class="spacer" />
      <button class="small" :disabled="busy" @click="emit('discardAside')">{{ t('batch.discard') }}</button>
      <button class="primary small" :disabled="busy" :title="t('batch.applyTitle')" @click="emit('releaseAside')">
        {{ t('batch.apply', { n: aside.length }) }}
      </button>
    </div>
    <div class="scroll">
      <ol v-if="findings.length" ref="list" class="list">
        <li
          v-for="(f, i) in findings"
          :key="i"
          :class="{ hot: hovered === i, sel: selected === i, doubt: f.likely_false, aside: aside?.includes(i) }"
          @mouseenter="emit('hover', i)"
          @mouseleave="emit('hover', null)"
        >
          <input
            v-if="releasable?.[i]"
            class="pick"
            type="checkbox"
            :checked="aside?.includes(i)"
            :disabled="busy"
            :aria-label="t('batch.pickLabel', { n: i + 1 })"
            :title="t('batch.pickTitle')"
            @click="emit('putAside', i, ($event as MouseEvent).shiftKey)"
          />
          <span v-else class="pick" />
          <button
            class="row"
            :aria-current="selected === i"
            :title="shown[i] ? t('findings.showTitle') : t('findings.notShownTitle')"
            @click="onRow(i, $event)"
          >
            <span class="num">{{ i + 1 }}</span>
            <span class="what">
              <strong>{{ entityLabel(f.entity) }}</strong>
              <span>{{ describeLocation(f.location) }}</span>
              <em v-if="!shown[i]">{{ t('findings.notShown') }}</em>
              <small v-if="f.likely_false" :title="t('findings.likelyFalseTitle')">{{ t('findings.likelyFalse') }}</small>
            </span>
            <span class="sure" :title="t('findings.confidenceTitle', { detector: f.detector })">
              {{ Math.round(f.confidence * 100) }} %
            </span>
          </button>
          <p v-if="selected === i && releasable?.[i]" class="release">
            <button
              class="small"
              :disabled="busy"
              :title="aside?.length ? t('batch.pickTitle') : t('marks.releaseTitle')"
              @click="emit('release', i)"
            >
              {{ aside?.length ? (aside.includes(i) ? t('batch.unpick') : t('batch.pick')) : t('marks.release') }}
            </button>
            <button v-if="others(i) > 0" class="small" :disabled="busy" :title="t('batch.sameTitle')" @click="emit('putAsideSame', i)">
              {{ t('batch.same', { n: others(i) + 1 }) }}
            </button>
          </p>
        </li>
      </ol>
      <p v-else class="none">{{ busy ? t('output.redacting') : t('output.nothingFound') }}</p>
      <section v-if="dropped?.length" class="dropped" :aria-label="t('findings.droppedTitle')">
        <h3>{{ t('findings.droppedTitle') }}</h3>
        <ul class="list">
          <li v-for="(f, i) in dropped" :key="i">
            <div class="row">
              <span class="what">
                <strong>{{ entityLabel(f.entity) }}</strong>
                <span>{{ describeLocation(f.location) }}</span>
                <small>{{ t('findings.dropped') }}</small>
              </span>
              <button
                v-if="fillable?.[i]"
                class="small"
                :disabled="busy"
                :title="t('findings.fillTitle')"
                @click="emit('fill', i)"
              >
                {{ t('findings.fill') }}
              </button>
            </div>
          </li>
        </ul>
      </section>
      <ExplainList v-if="readings" :readings="readings" />
      <p v-else class="more">
        <button class="small" :disabled="busy" :title="t('findings.explainTitle')" @click="emit('explain')">
          {{ t('findings.explain') }}
        </button>
      </p>
    </div>
  </aside>
</template>

<style scoped>
.panel {
  grid-area: panel;
  display: flex;
  flex-direction: column;
  min-height: 0;
  border-left: 1px solid var(--border);
  background: var(--surface);
}
header {
  display: flex;
  align-items: center;
  gap: var(--space-2);
  height: 44px;
  flex: none;
  padding: 0 var(--space-3) 0 var(--space-4);
  border-bottom: 1px solid var(--border);
  background: var(--surface-2);
}
h2 {
  font-size: 14px;
}
.count {
  color: var(--text-muted);
  font-size: 12.5px;
}
.spacer {
  flex: 1;
}
.scroll {
  flex: 1;
  overflow: auto;
}
.more {
  margin: 0;
  padding: var(--space-3) var(--space-4);
}
.list {
  margin: 0;
  padding: var(--space-1) 0;
  list-style: none;
}
li {
  position: relative;
  border-bottom: 1px solid var(--border);
}
/* The box to put a finding aside (ADR-0082), left of its row. */
.pick {
  position: absolute;
  top: 12px;
  left: 6px;
  width: 14px;
  height: 14px;
  margin: 0;
}
li.aside .what strong {
  text-decoration: line-through;
  color: var(--text-muted);
}
.batch {
  display: flex;
  align-items: center;
  gap: var(--space-2);
  padding: var(--space-2) var(--space-3) var(--space-2) var(--space-4);
  border-bottom: 1px solid var(--border);
  background: var(--accent-soft);
  font-size: 12.5px;
}
.batch button {
  flex: none;
  white-space: nowrap;
}
li.hot {
  background: var(--accent-soft);
}
li.sel {
  background: var(--accent-soft);
  box-shadow: inset 3px 0 0 var(--accent);
}
.row {
  display: flex;
  align-items: center;
  gap: var(--space-3);
  width: 100%;
  padding: var(--space-2) var(--space-4) var(--space-2) 26px;
  border: 0;
  border-radius: 0;
  background: none;
  color: inherit;
  font-size: 13px;
  text-align: left;
}
.num {
  flex: none;
  min-width: 22px;
  height: 22px;
  padding: 0 4px;
  border-radius: 99px;
  background: var(--surface-3);
  color: var(--text-2);
  font-size: 11.5px;
  font-variant-numeric: tabular-nums;
  text-align: center;
  line-height: 22px;
}
.what {
  display: flex;
  flex-direction: column;
  min-width: 0;
  flex: 1;
}
.what em {
  color: var(--warn-text);
  font-size: 12px;
  font-style: normal;
}
.what small {
  color: var(--text-muted);
  font-size: 12px;
  font-style: italic;
}
li.doubt strong {
  color: var(--text-muted);
}
.what span {
  color: var(--text-muted);
  font-size: 12px;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.sure {
  color: var(--text-muted);
  font-size: 12px;
  font-variant-numeric: tabular-nums;
}
.dropped h3 {
  margin: 0;
  padding: var(--space-3) var(--space-4) var(--space-1);
  color: var(--text-muted);
  font-size: 12.5px;
  font-weight: 600;
}
.release {
  margin: 0;
  padding: 0 var(--space-4) var(--space-2) calc(var(--space-4) + 22px + var(--space-3));
}
.none {
  padding: var(--space-4);
  color: var(--text-muted);
  font-size: 13px;
}
@media (max-width: 900px) {
  .panel {
    border-left: 0;
    border-top: 1px solid var(--border);
  }
}
</style>
