import { reportStorageError } from "./toastStore";
import { KisekiStudio } from "kiseki-studio-native";
import {
  bumpFrameTick,
  isPlaying,
  refreshStudioState,
  renderStyle,
  showEmitterEnabled,
  showGridEnabled,
  showTargetEnabled,
  showTerrainEnabled,
} from "./kernelStore";
import type { AccelerationMode, RenderStyle } from "./types";

// Deterministic timeline & playback actions
export function togglePlaying() {
  KisekiStudio.setPlaying(!isPlaying());
  refreshStudioState();
}

export function scrubToTime(t: number) {
  KisekiStudio.setPlaying(false);
  KisekiStudio.setSimTime(t);
  refreshStudioState();
}

export function jumpToTime(t: number) {
  KisekiStudio.setSimTime(t);
  refreshStudioState();
}

export function stepSimTime(delta: number) {
  KisekiStudio.stepTime(delta);
  refreshStudioState();
}

export function setPlaybackSpeed(speed: number) {
  KisekiStudio.setPlaybackSpeed(speed);
  refreshStudioState();
}

// Viewport overlay, render style & camera actions
export function toggleHomingTarget() {
  KisekiStudio.setShowTarget(!showTargetEnabled());
  refreshStudioState();
}

export function toggleVoxelTerrain() {
  KisekiStudio.setShowTerrain(!showTerrainEnabled());
  refreshStudioState();
}

export function toggleWorldGrid() {
  setShowGrid(!showGridEnabled());
}

export function toggleEmitterAnchor() {
  KisekiStudio.setShowEmitter(!showEmitterEnabled());
  refreshStudioState();
}

export function setAutoOrbit(enabled: boolean) {
  reportStorageError(KisekiStudio.setAutoOrbit(enabled));
  refreshStudioState();
}

export function setShowGrid(enabled: boolean) {
  reportStorageError(KisekiStudio.setShowGrid(enabled));
  refreshStudioState();
}

export function setAccelerationMode(mode: AccelerationMode) {
  reportStorageError(KisekiStudio.setAccelerationMode(mode));
  refreshStudioState();
}

export function setRenderStyle(style: RenderStyle) {
  reportStorageError(KisekiStudio.setRenderStyle(style));
  refreshStudioState();
}

export function toggleRenderStyle() {
  setRenderStyle(renderStyle() === "3d" ? "2d" : "3d");
}

export function orbitCamera(dyaw: number, dpitch: number) {
  KisekiStudio.orbitBy(dyaw, dpitch);
  bumpFrameTick();
}

export function panCamera(dxPx: number, dyPx: number) {
  KisekiStudio.panBy(dxPx, dyPx);
  bumpFrameTick();
}

export function zoomCamera(factor: number) {
  KisekiStudio.zoomBy(factor);
  bumpFrameTick();
}

export function focusCameraOnEmitter() {
  KisekiStudio.focusEmitter();
  refreshStudioState();
}

export function setCameraPreset(preset: "persp" | "top" | "side") {
  KisekiStudio.setCameraPreset(preset);
  refreshStudioState();
}

export function setOrbitDistance(distance: number) {
  KisekiStudio.setOrbitDistance(distance);
  refreshStudioState();
}

export function resetStudioCamera() {
  KisekiStudio.resetCamera();
  refreshStudioState();
}

// MCP bridge control
export function setMcpBridge(enabled: boolean, port: number): string {
  const err = KisekiStudio.setMcpBridge(enabled, port);
  refreshStudioState();
  return err;
}
