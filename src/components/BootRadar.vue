<script setup lang="ts">
defineProps<{ title: string; steps: { label: string; done: boolean; active: boolean }[] }>();
</script>

<template>
  <div class="boot" role="status" aria-live="polite">
    <div class="radar" aria-hidden="true">
      <span class="ring r1" />
      <span class="ring r2" />
      <span class="ring r3" />
      <span class="sweep" />
      <span class="blip b1" />
      <span class="blip b2" />
      <span class="blip b3" />
    </div>
    <div class="boot-text">
      <div class="hud-label">{{ title }}</div>
      <ul class="boot-steps">
        <li v-for="step in steps" :key="step.label" :class="{ done: step.done, active: step.active }">
          <span class="boot-mark">{{ step.done ? "✓" : "" }}</span>{{ step.label }}
        </li>
      </ul>
    </div>
  </div>
</template>

<style scoped>
@keyframes boot-in {
  from {
    opacity: 0;
    transform: translateY(10px);
  }
}

.boot {
  display: flex;
  align-items: center;
  justify-content: center;
  gap: 40px;
  padding: 70px 20px;
  animation: boot-in 0.4s ease-out both;
}

.radar {
  position: relative;
  width: 150px;
  height: 150px;
  flex: none;
  border-radius: 50%;
  border: 1px solid rgb(var(--accent-rgb) / 45%);
  background: radial-gradient(circle, rgb(var(--accent-rgb) / 10%), transparent 70%);
  box-shadow: 0 0 30px rgb(var(--accent-rgb) / 15%), inset 0 0 20px rgb(var(--accent-rgb) / 10%);
  overflow: hidden;
}

.ring {
  position: absolute;
  inset: 0;
  margin: auto;
  border-radius: 50%;
  border: 1px solid rgb(var(--accent-rgb) / 22%);
}

.r1 {
  width: 33%;
  height: 33%;
}

.r2 {
  width: 66%;
  height: 66%;
}

.r3 {
  width: 100%;
  height: 100%;
  border: none;
  background:
    linear-gradient(rgb(var(--accent-rgb) / 18%), rgb(var(--accent-rgb) / 18%)) center / 1px 100% no-repeat,
    linear-gradient(rgb(var(--accent-rgb) / 18%), rgb(var(--accent-rgb) / 18%)) center / 100% 1px no-repeat;
}

.sweep {
  position: absolute;
  inset: 0;
  border-radius: 50%;
  background: conic-gradient(from 0deg, transparent 0deg 290deg, rgb(var(--accent-rgb) / 50%) 360deg);
  animation: radar-spin 2s linear infinite;
}

@keyframes radar-spin {
  to {
    transform: rotate(360deg);
  }
}

.blip {
  position: absolute;
  width: 6px;
  height: 6px;
  border-radius: 50%;
  background: var(--accent);
  box-shadow: 0 0 10px var(--accent);
  opacity: 0;
  animation: blip 2s ease-out infinite;
}

.b1 {
  top: 26%;
  left: 62%;
  animation-delay: 0.25s;
}

.b2 {
  top: 64%;
  left: 70%;
  animation-delay: 0.75s;
}

.b3 {
  top: 58%;
  left: 24%;
  animation-delay: 1.45s;
}

@keyframes blip {
  0% {
    opacity: 0;
    transform: scale(0.4);
  }

  8% {
    opacity: 1;
    transform: scale(1.3);
  }

  60% {
    opacity: 0;
    transform: scale(1);
  }
}

.boot-text {
  display: flex;
  flex-direction: column;
  gap: 12px;
  min-width: 260px;
}

.boot-steps {
  list-style: none;
  margin: 0;
  padding: 0;
  display: flex;
  flex-direction: column;
  gap: 7px;
  font-family: var(--font-mono);
  font-size: 13px;
  color: var(--muted);
}

.boot-steps li {
  display: flex;
  align-items: center;
  gap: 10px;
  transition: color 0.2s;
}

.boot-steps li.active {
  color: var(--text);
}

.boot-steps li.active::after {
  content: "▍";
  color: var(--accent);
  animation: pulse 0.9s steps(2) infinite;
}

.boot-steps li.done {
  color: var(--ok);
}

.boot-mark {
  display: inline-grid;
  place-items: center;
  width: 16px;
  height: 16px;
  border: 1px solid currentcolor;
  border-radius: 3px;
  font-size: 11px;
}
</style>
