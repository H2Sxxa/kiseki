import { KisekiStudio } from "kiseki-studio-native";
import { signal } from "nsh";
import { t } from "nsh/i18n";
import { showToast } from "./toastStore";

export type ExportFormat = "mp4" | "webm" | "gif" | "png_seq";
export type ExportCameraPreset = "current" | "top" | "persp" | "side";
export type ExportCameraMotion = "static" | "orbit";

export interface ExportRequestDto {
  outputPath: string;
  width: number;
  height: number;
  fps: number;
  format: ExportFormat;
  cameraPreset: ExportCameraPreset;
  cameraMotion: ExportCameraMotion;
  orbitDegPerSec: number;
  startTime: number;
  endTime: number;
  ffmpegPath: string;
}

export interface ExportStatusDto {
  running: boolean;
  done: boolean;
  cancelled: boolean;
  currentFrame: number;
  totalFrames: number;
  elapsedSecs: number;
  outputPath: string;
  error: string;
  ffmpegAvailable: boolean;
  ffmpegVersion: string;
}

const DEFAULT_STATUS: ExportStatusDto = {
  running: false,
  done: false,
  cancelled: false,
  currentFrame: 0,
  totalFrames: 0,
  elapsedSecs: 0,
  outputPath: "",
  error: "",
  ffmpegAvailable: false,
  ffmpegVersion: "",
};

const _exportStatus = signal<ExportStatusDto>(DEFAULT_STATUS);
let _pollTimer: ReturnType<typeof setInterval> | undefined;

export const exportStatus = () => _exportStatus();

function parseStatus(raw: string): ExportStatusDto {
  try {
    return { ...DEFAULT_STATUS, ...(JSON.parse(raw) as Partial<ExportStatusDto>) };
  } catch {
    return DEFAULT_STATUS;
  }
}

export function refreshExportStatus(reprobe = false, ffmpegPath = ""): ExportStatusDto {
  const next = parseStatus(KisekiStudio.exportStatusJson(reprobe, ffmpegPath));
  const prev = _exportStatus();
  _exportStatus.set(next);

  if (prev.running && !next.running) {
    stopExportPolling();
    if (next.error) {
      showToast({ key: "export:err", kind: "error", message: next.error });
    } else if (next.cancelled) {
      showToast({ key: "export:cancel", kind: "warning", message: t("export.toastCancelled") });
    } else if (next.done) {
      showToast({
        key: "export:done",
        kind: "success",
        message: `${t("export.toastDone")}: ${next.outputPath}`,
      });
    }
  }
  return next;
}

function stopExportPolling() {
  if (_pollTimer !== undefined) {
    clearInterval(_pollTimer);
    _pollTimer = undefined;
  }
}

function startExportPolling() {
  stopExportPolling();
  _pollTimer = setInterval(() => {
    refreshExportStatus(false, "");
  }, 160);
}

export function pickExportDestination(format: ExportFormat, defaultStem: string): string {
  return KisekiStudio.pickExportDestination(format, defaultStem);
}

export function startVideoExport(req: ExportRequestDto): string {
  const err = KisekiStudio.startVideoExport(JSON.stringify(req));
  if (err) {
    showToast({ key: "export:err", kind: "error", message: err });
    refreshExportStatus(false, req.ffmpegPath);
    return err;
  }
  refreshExportStatus(false, req.ffmpegPath);
  startExportPolling();
  return "";
}

export function cancelVideoExport() {
  KisekiStudio.cancelVideoExport();
}
