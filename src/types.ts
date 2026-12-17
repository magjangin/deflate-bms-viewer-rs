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
}

export interface SongDetailResponse {
  songId: string;
  coverDataUrl: string | null;
  charts: ChartViewItem[];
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
