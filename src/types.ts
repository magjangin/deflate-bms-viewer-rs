import type { ListRow } from "./SongRow";

export interface ChartSlot {
  name: string;
  difficulty: string;
  koreoPathId: number;
  containerPath: string;
  splitTrackPathIds: Record<string, number>;
}

export interface SongEntry {
  id: string;
  title: string;
  bundlePath: string;
  charts: ChartSlot[];
  coverPathId: number | null;
  coverContainerPath: string | null;
  audioPathId: number | null;
  audioContainerPath: string | null;
  row: ListRow;
}

export interface IndexResponse {
  gameRoot: string;
  bundlePath: string;
  totalSongs: number;
  totalCharts: number;
  durationMs: number;
  songs: SongEntry[];
}

export interface ChartViewItem {
  name: string;
  difficulty: string;
  sampleRate: number;
  initialBpm: number;
  durationSec: number;
  totalNotes: number;
  tapCount: number;
  holdCount: number;
  laneNames: string[];
  bpmChangeCount: number;
  bmsText: string;
  rawPreviewText: string;
  /** BMS 변환 중 생긴 경고 (겹친 이벤트 병합, BPM 테이블 초과, 동기 불일치) */
  bmsWarnings: string[];
}

export interface SongDetailResponse {
  songId: string;
  coverDataUrl: string | null;
  charts: ChartViewItem[];
  /** 파싱에 실패한 차트별 오류 (`이름 (난이도): 사유`) */
  chartErrors: string[];
  loadMs: number;
}

export interface ExtractOptions {
  formats: string[];
  includeBms: boolean;
  includeCover: boolean;
  includeInfo: boolean;
}

export interface SongExportResult {
  songId: string;
  title: string;
  outputDir: string;
  exportedFiles: string[];
  bmsCount: number;
  warnings: string[];
  error: string | null;
}

export interface ExtractBatchResult {
  total: number;
  succeeded: number;
  failed: number;
  durationMs: number;
  results: SongExportResult[];
}
