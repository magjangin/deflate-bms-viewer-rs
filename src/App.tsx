import { useCallback, useDeferredValue, useEffect, useMemo, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { open, save } from "@tauri-apps/plugin-dialog";
import {
  CheckSquare,
  Copy,
  Download,
  FileCode2,
  FolderOpen,
  Loader2,
  Music,
  RefreshCw,
  Save,
  Search,
  Square,
  X,
} from "lucide-react";
import { fullTitle, SongRow } from "./SongRow";
import type {
  ChartViewItem,
  ExtractBatchResult,
  ExtractOptions,
  IndexResponse,
  SongDetailResponse,
  SongEntry,
} from "./types";

type RightTab = "bms" | "raw" | "export";
type DiffFilter = "ALL" | "EZ" | "NM" | "HD" | "EX";

const RESERVED_DEVICE_RE = /^(?:CON|PRN|AUX|NUL|CONIN\$|CONOUT\$|(?:COM|LPT)[1-9\u00b9\u00b2\u00b3])$/i;
const MAX_EXPORT_RESULT_ROWS = 200;
const DETAIL_REPEAT_DEBOUNCE_MS = 120;

function sanitizeSaveName(raw: string): string {
  let s = raw.replace(/[<>:"/\\|?*\x00-\x1f\x7f]/g, "_").trim().replace(/[. ]+$/, "");
  if (!s) return "chart";
  const dot = s.indexOf(".");
  const stem = (dot === -1 ? s : s.slice(0, dot)).trimEnd();
  if (RESERVED_DEVICE_RE.test(stem)) {
    s = dot === -1 ? `${s}_` : `${s.slice(0, dot)}_${s.slice(dot)}`;
  }
  return s;
}

export default function App() {
  const [gamePath, setGamePath] = useState("");
  const [ffmpegPath, setFfmpegPath] = useState<string | null>(null);
  const [bundlePath, setBundlePath] = useState("");
  const [songs, setSongs] = useState<SongEntry[]>([]);
  const [totalCharts, setTotalCharts] = useState(0);
  const [scanMs, setScanMs] = useState<number | null>(null);
  const [loading, setLoading] = useState(false);

  const [search, setSearch] = useState("");
  const [diffFilter, setDiffFilter] = useState<DiffFilter>("ALL");
  const [checkedIds, setCheckedIds] = useState<Set<string>>(new Set());

  const [selectedSongId, setSelectedSongId] = useState<string | null>(null);
  const [detail, setDetail] = useState<SongDetailResponse | null>(null);
  const [detailLoading, setDetailLoading] = useState(false);
  const [selectedChartIdx, setSelectedChartIdx] = useState(0);
  const [activeTab, setActiveTab] = useState<RightTab>("bms");

  const [audioFormats, setAudioFormats] = useState<string[]>(["ogg"]);
  const [includeBms, setIncludeBms] = useState(true);
  const [includeCover, setIncludeCover] = useState(true);
  const [includeInfo, setIncludeInfo] = useState(true);
  const [exporting, setExporting] = useState(false);
  const [exportProgress, setExportProgress] = useState<{ done: number; total: number } | null>(null);
  const [savingBms, setSavingBms] = useState(false);
  const [batchResult, setBatchResult] = useState<ExtractBatchResult | null>(null);
  const [lastExportRoot, setLastExportRoot] = useState<string>("");

  const [status, setStatus] = useState("초기화 중...");
  const scanReqRef = useRef(0);
  const detailReqRef = useRef(0);
  const detailTimerRef = useRef<number | null>(null);
  const exportingRef = useRef(false);
  const savingRef = useRef(false);
  const scrollRafRef = useRef<number | null>(null);
  const songListRef = useRef<HTMLDivElement | null>(null);
  const filteredSongsRef = useRef<SongEntry[]>([]);
  const selectedSongIdRef = useRef<string | null>(null);
  const deferredSearch = useDeferredValue(search);

  useEffect(() => {
    let active = true;
    let unlisten: (() => void) | undefined;
    listen<{ done: number; total: number }>("export-progress", (ev) => {
      if (!active || !exportingRef.current) return;
      const { done, total } = ev.payload;
      setExportProgress({ done, total });
      setStatus(`추출 중... (${done}/${total})`);
    })
      .then((fn) => {
        if (active) unlisten = fn;
        else fn();
      })
      .catch(() => {});
    return () => {
      active = false;
      unlisten?.();
    };
  }, []);

  useEffect(() => {
    let cancelled = false;
    (async () => {
      try {
        const [defPath, ff] = await invoke<[string, string | null]>("get_default_paths");
        if (cancelled) return;
        setGamePath(defPath);
        setFfmpegPath(ff);
        await scanLibrary(defPath);
      } catch (e) {
        if (!cancelled) setStatus(`초기화 오류: ${String(e)}`);
      }
    })();
    return () => {
      cancelled = true;
      scanReqRef.current += 1;
      detailReqRef.current += 1;
      if (detailTimerRef.current !== null) {
        window.clearTimeout(detailTimerRef.current);
        detailTimerRef.current = null;
      }
    };
  }, []);

  async function scanLibrary(targetPath?: string) {
    if (exportingRef.current) return;
    const p = targetPath ?? gamePath;
    const reqId = ++scanReqRef.current;
    detailReqRef.current += 1;
    if (detailTimerRef.current !== null) {
      window.clearTimeout(detailTimerRef.current);
      detailTimerRef.current = null;
    }
    setLoading(true);
    setDetailLoading(false);
    setStatus("번들 메타데이터 인덱싱 중...");
    try {
      const res = await invoke<IndexResponse>("load_library", { path: p });
      if (reqId !== scanReqRef.current) return;
      setGamePath(res.gameRoot);
      setBundlePath(res.bundlePath);
      setSongs(res.songs);
      setTotalCharts(res.totalCharts);
      setScanMs(res.durationMs);
      setCheckedIds(new Set());
      setSelectedSongId(null);
      setDetail(null);
      setSelectedChartIdx(0);
      setStatus(`${res.totalSongs}곡 / 차트 ${res.totalCharts}개 인덱싱 완료 (${res.durationMs} ms)`);
      if (res.songs.length > 0) {
        selectSong(res.songs[0].id);
      }
    } catch (e) {
      if (reqId === scanReqRef.current) {
        setStatus(`스캔 실패: ${String(e)}`);
      }
    } finally {
      if (reqId === scanReqRef.current) {
        setLoading(false);
      }
    }
  }

  async function pickGameFolder() {
    if (exportingRef.current || loading) return;
    try {
      const picked = await open({
        directory: true,
        multiple: false,
        title: "DEFLATE 게임 폴더 선택",
      });
      if (typeof picked === "string" && picked) {
        setGamePath(picked);
        await scanLibrary(picked);
      }
    } catch (e) {
      setStatus(`폴더 선택 실패: ${String(e)}`);
    }
  }

  const selectSong = useCallback(async (songId: string, deferLoad = false) => {
    const reqId = ++detailReqRef.current;
    if (detailTimerRef.current !== null) {
      window.clearTimeout(detailTimerRef.current);
      detailTimerRef.current = null;
    }
    setSelectedSongId(songId);
    setDetail(null);
    setDetailLoading(true);
    setSelectedChartIdx(0);
    setStatus(`곡 ${songId} 차트 및 커버 로드 중...`);
    const runFetch = async () => {
      try {
        const res = await invoke<SongDetailResponse>("load_song_detail", { songId });
        if (reqId !== detailReqRef.current) return;
        setDetail(res);
        if (res.chartErrors.length > 0) {
          setStatus(
            `곡 ${songId}: ${res.chartErrors.length}개 차트를 읽지 못했습니다: ${res.chartErrors.join(" / ")}`,
          );
        } else {
          setStatus(`곡 ${songId} 로드 완료 (${res.charts.length}개 난이도, ${res.loadMs} ms)`);
        }
      } catch (e) {
        if (reqId === detailReqRef.current) {
          setDetail(null);
          setStatus(`곡 로드 실패: ${String(e)}`);
        }
      } finally {
        if (reqId === detailReqRef.current) {
          setDetailLoading(false);
        }
      }
    };
    if (deferLoad) {
      detailTimerRef.current = window.setTimeout(() => {
        detailTimerRef.current = null;
        void runFetch();
      }, DETAIL_REPEAT_DEBOUNCE_MS);
      return;
    }
    await runFetch();
  }, []);

  const searchBlobs = useMemo(() => {
    const map = new Map<string, string>();
    for (const s of songs) {
      const blob = [
        s.id,
        s.title,
        s.row.title,
        s.row.artist ?? "",
        ...s.charts.map((c) => c.name),
      ]
        .join(" ")
        .normalize("NFC")
        .toLowerCase();
      map.set(s.id, blob);
    }
    return map;
  }, [songs]);

  const filteredSongs = useMemo(() => {
    const tokens = deferredSearch
      .normalize("NFC")
      .trim()
      .toLowerCase()
      .split(/\s+/)
      .filter(Boolean);
    return songs.filter((s) => {
      if (diffFilter !== "ALL") {
        const hasDiff = s.charts.some((c) => {
          const d = c.difficulty.toUpperCase();
          if (diffFilter === "EX") return d === "EX" || d === "SP";
          if (diffFilter === "EZ") return d === "EZ" || d === "EASY";
          if (diffFilter === "NM") return d === "NM" || d === "NORMAL";
          if (diffFilter === "HD") return d === "HD" || d === "HARD";
          return true;
        });
        if (!hasDiff) return false;
      }
      if (tokens.length === 0) return true;
      const blob = searchBlobs.get(s.id) ?? "";
      return tokens.every((t) => blob.includes(t));
    });
  }, [songs, searchBlobs, deferredSearch, diffFilter]);

  filteredSongsRef.current = filteredSongs;
  selectedSongIdRef.current = selectedSongId;

  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key !== "ArrowUp" && e.key !== "ArrowDown") return;
      if (e.ctrlKey || e.metaKey || e.altKey || e.shiftKey) return;
      const target = e.target as HTMLElement | null;
      const active = document.activeElement as HTMLElement | null;
      for (const el of [target, active]) {
        if (!el) continue;
        const tag = el.tagName;
        if (tag === "INPUT" || tag === "TEXTAREA" || tag === "SELECT" || el.isContentEditable) {
          return;
        }
      }
      const list = filteredSongsRef.current;
      if (list.length === 0) return;
      const curIdx = list.findIndex((s) => s.id === selectedSongIdRef.current);
      const nextIdx =
        e.key === "ArrowDown"
          ? curIdx === -1 ? 0 : Math.min(curIdx + 1, list.length - 1)
          : curIdx === -1 ? 0 : Math.max(curIdx - 1, 0);
      const next = list[nextIdx];
      if (!next) return;
      e.preventDefault();
      if (next.id !== selectedSongIdRef.current) {
        void selectSong(next.id, e.repeat);
      }
      if (scrollRafRef.current !== null) {
        cancelAnimationFrame(scrollRafRef.current);
      }
      scrollRafRef.current = requestAnimationFrame(() => {
        scrollRafRef.current = null;
        const rowEl = songListRef.current?.querySelector<HTMLElement>(
          `[data-song-id="${CSS.escape(next.id)}"]`,
        );
        rowEl?.scrollIntoView({ block: "nearest" });
      });
    };
    window.addEventListener("keydown", onKeyDown);
    return () => {
      window.removeEventListener("keydown", onKeyDown);
      if (scrollRafRef.current !== null) {
        cancelAnimationFrame(scrollRafRef.current);
        scrollRafRef.current = null;
      }
    };
  }, [selectSong]);

  const selectedSong = useMemo(
    () => songs.find((s) => s.id === selectedSongId) ?? null,
    [songs, selectedSongId],
  );

  const activeDetail = detail && detail.songId === selectedSongId ? detail : null;

  const currentChart: ChartViewItem | null =
    activeDetail && activeDetail.charts.length > 0
      ? activeDetail.charts[Math.min(selectedChartIdx, activeDetail.charts.length - 1)]
      : null;
  const deferredBmsText = useDeferredValue(currentChart?.bmsText ?? "");
  const deferredRawText = useDeferredValue(currentChart?.rawPreviewText ?? "");

  const batchResultView = useMemo(() => {
    if (!batchResult) return { rows: [], hidden: 0, total: 0 };
    const failed = batchResult.results.filter((r) => Boolean(r.error));
    const ok = batchResult.results.filter((r) => !r.error);
    const ordered = [...failed, ...ok];
    return {
      rows: ordered.slice(0, MAX_EXPORT_RESULT_ROWS),
      hidden: Math.max(0, ordered.length - MAX_EXPORT_RESULT_ROWS),
      total: ordered.length,
    };
  }, [batchResult]);

  const toggleCheck = useCallback((id: string) => {
    setCheckedIds((prev) => {
      const next = new Set(prev);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });
  }, []);

  function toggleAllFiltered() {
    const allChecked =
      filteredSongs.length > 0 && filteredSongs.every((s) => checkedIds.has(s.id));
    setCheckedIds((prev) => {
      const next = new Set(prev);
      if (allChecked) {
        for (const s of filteredSongs) next.delete(s.id);
      } else {
        for (const s of filteredSongs) next.add(s.id);
      }
      return next;
    });
  }

  function toggleFormat(fmt: string) {
    setAudioFormats((prev) =>
      prev.includes(fmt) ? prev.filter((f) => f !== fmt) : [...prev, fmt],
    );
  }

  async function copyBms() {
    if (!currentChart) return;
    try {
      await navigator.clipboard.writeText(currentChart.bmsText);
      setStatus("BMS 텍스트를 클립보드에 복사했습니다.");
    } catch (e) {
      setStatus(`클립보드 복사 실패: ${String(e)}`);
    }
  }

  async function saveBmsFile() {
    if (!selectedSong || !activeDetail || !currentChart || savingRef.current || savingBms || detailLoading) return;
    savingRef.current = true;
    setSavingBms(true);
    try {
      const safeBase = sanitizeSaveName(`${selectedSong.id}_${currentChart.name}`);
      const target = await save({
        title: "BMS 파일 저장",
        defaultPath: `${safeBase}.bms`,
        filters: [{ name: "BMS Chart", extensions: ["bms"] }],
      });
      if (!target) return;
      const bytes = await invoke<number>("save_text_file", {
        path: target,
        content: currentChart.bmsText,
      });
      setStatus(`BMS 저장 완료: ${target} (${bytes.toLocaleString()} B)`);
    } catch (e) {
      setStatus(`BMS 저장 실패: ${String(e)}`);
    } finally {
      savingRef.current = false;
      setSavingBms(false);
    }
  }

  async function runExport(ids: string[]) {
    if (exporting || exportingRef.current || loading || ids.length === 0) return;
    if (audioFormats.length === 0 && !includeBms && !includeCover && !includeInfo) {
      setActiveTab("export");
      setStatus("추출할 항목을 하나 이상 선택하세요.");
      return;
    }
    exportingRef.current = true;
    let outDir: string | string[] | null;
    try {
      outDir = await open({
        directory: true,
        multiple: false,
        title: `추출할 상위 폴더 선택 (${ids.length}곡)`,
      });
    } catch (e) {
      exportingRef.current = false;
      setStatus(`출력 폴더 선택 실패: ${String(e)}`);
      return;
    }
    if (typeof outDir !== "string" || !outDir) {
      exportingRef.current = false;
      return;
    }

    setExporting(true);
    setExportProgress({ done: 0, total: ids.length });
    setActiveTab("export");
    setLastExportRoot(outDir);
    setStatus(`${ids.length}곡 병렬 추출 중... (0/${ids.length})`);
    try {
      const options: ExtractOptions = {
        formats: audioFormats,
        includeBms,
        includeCover,
        includeInfo,
      };
      const res = await invoke<ExtractBatchResult>("export_songs", {
        songIds: ids,
        outputDir: outDir,
        options,
      });
      setBatchResult(res);
      setStatus(
        `추출 완료: 성공 ${res.succeeded} / 실패 ${res.failed} (${res.durationMs} ms)`,
      );
    } catch (e) {
      setStatus(`추출 실패: ${String(e)}`);
    } finally {
      exportingRef.current = false;
      setExporting(false);
      setExportProgress(null);
    }
  }

  async function openInExplorer(path: string) {
    if (!path) return;
    try {
      await invoke("open_folder", { path });
    } catch (e) {
      setStatus(`폴더 열기 실패: ${String(e)}`);
    }
  }

  const allFilteredChecked =
    filteredSongs.length > 0 && filteredSongs.every((s) => checkedIds.has(s.id));

  return (
    <div className="app-shell">
      <header className="topbar">
        <div className="brand">
          <Music size={18} color="#38bdf8" />
          <span className="brand-title">DEFLATE BMS Viewer RS</span>
          <span className="brand-pill">
            {songs.length}곡 · {totalCharts}차트
          </span>
        </div>
        <div className="path-bar">
          <input
            className="text-input"
            value={gamePath}
            onChange={(e) => setGamePath(e.target.value)}
            placeholder="DEFLATE 게임 폴더 또는 .bundle 경로"
          />
          <button className="btn" onClick={pickGameFolder} disabled={loading || exporting}>
            <FolderOpen size={14} /> 폴더
          </button>
          <button className="btn btn-primary" onClick={() => scanLibrary()} disabled={loading || exporting}>
            <RefreshCw size={14} className={loading ? "spin" : ""} /> 스캔
          </button>
        </div>
      </header>

      <main className="workspace">
        <section className="left-pane">
          <div className="left-controls">
            <div className="search-box">
              <Search size={14} color="#8b9bb4" />
              <input
                value={search}
                onChange={(e) => setSearch(e.target.value)}
                onKeyDown={(e) => {
                  if (e.key === "Escape" && search) {
                    e.preventDefault();
                    setSearch("");
                  }
                }}
                placeholder="제목, 아티스트, ID, 차트명 검색..."
              />
              {search && (
                <button
                  type="button"
                  aria-label="검색어 지우기"
                  title="검색어 지우기 (Esc)"
                  onClick={() => setSearch("")}
                  style={{
                    display: "inline-flex",
                    alignItems: "center",
                    background: "transparent",
                    border: "none",
                    color: "#8b9bb4",
                    cursor: "pointer",
                    padding: 2,
                  }}
                >
                  <X size={13} />
                </button>
              )}
            </div>

            <div className="cat-pills">
              {(["ALL", "EZ", "NM", "HD", "EX"] as DiffFilter[]).map((df) => (
                <button
                  key={df}
                  className={`pill ${diffFilter === df ? "active" : ""}`}
                  onClick={() => setDiffFilter(df)}
                >
                  {df === "ALL" ? "전체" : df === "EX" ? "EX/SP" : df}
                </button>
              ))}
            </div>

            <div className="bulk-row">
              <button className="btn" onClick={toggleAllFiltered} disabled={filteredSongs.length === 0}>
                {allFilteredChecked ? <CheckSquare size={13} /> : <Square size={13} />}
                전체 선택 ({filteredSongs.length})
              </button>
              <button
                className="btn btn-pink"
                disabled={checkedIds.size === 0 || exporting || loading}
                onClick={() => runExport(Array.from(checkedIds))}
              >
                <Download size={13} /> 선택 추출 ({checkedIds.size})
              </button>
            </div>
          </div>

          <div className="song-list" role="listbox" aria-label="곡 목록" ref={songListRef}>
            {filteredSongs.map((s) => (
              <SongRow
                key={s.id}
                id={s.id}
                row={s.row}
                selected={selectedSongId === s.id}
                checked={checkedIds.has(s.id)}
                onSelectId={selectSong}
                onCheckId={toggleCheck}
              />
            ))}
            {filteredSongs.length === 0 && (
              <div className="empty-state" style={{ padding: 24 }}>
                {loading ? "스캔 중..." : "표시할 곡이 없습니다."}
              </div>
            )}
          </div>
        </section>

        <section className="right-pane">
          <div className="detail-header">
            <div className="cover-box">
              {activeDetail?.coverDataUrl ? (
                <img src={activeDetail.coverDataUrl} alt={selectedSong?.title ?? "cover"} />
              ) : detailLoading ? (
                <Loader2 size={18} className="spin" />
              ) : (
                <span>No Cover</span>
              )}
            </div>
            <div className="detail-meta">
              <div className="detail-title">
                {selectedSong ? fullTitle(selectedSong.row) : "곡을 선택하세요"}
              </div>
              <div className="detail-sub">
                {selectedSong && (
                  <>
                    <span>{selectedSong.id}</span>
                    <span>· 차트 {selectedSong.charts.length}개</span>
                    {selectedSong.audioContainerPath && (
                      <span>· 오디오: {selectedSong.audioContainerPath}</span>
                    )}
                    {selectedSong.coverContainerPath && (
                      <span>· 커버: {selectedSong.coverContainerPath}</span>
                    )}
                  </>
                )}
              </div>
            </div>
            <button
              className="btn btn-primary"
              disabled={!selectedSong || exporting || loading}
              onClick={() => selectedSong && runExport([selectedSong.id])}
            >
              <Download size={14} /> 이 곡 패키지 추출
            </button>
          </div>

          <div className="tab-bar">
            <div className="tabs">
              <button
                className={`tab-btn ${activeTab === "bms" ? "active" : ""}`}
                onClick={() => setActiveTab("bms")}
              >
                BMS 뷰어
              </button>
              <button
                className={`tab-btn ${activeTab === "raw" ? "active" : ""}`}
                onClick={() => setActiveTab("raw")}
              >
                Koreography 원본 정보
              </button>
              <button
                className={`tab-btn ${activeTab === "export" ? "active" : ""}`}
                onClick={() => setActiveTab("export")}
              >
                추출 설정 & 결과
              </button>
            </div>
            {activeTab === "bms" && currentChart && (
              <div style={{ display: "flex", gap: 6 }}>
                <button className="btn" onClick={copyBms}>
                  <Copy size={13} /> 복사
                </button>
                <button
                  className="btn btn-primary"
                  onClick={saveBmsFile}
                  disabled={exporting || savingBms || detailLoading}
                >
                  <Save size={13} /> .bms 저장
                </button>
              </div>
            )}
          </div>

          {activeTab === "bms" && (
            <div className="tab-body">
              {!detailLoading && activeDetail && activeDetail.chartErrors.length > 0 && (
                <div className="notice-box notice-error">
                  {activeDetail.chartErrors.length}개 차트를 읽지 못했습니다:
                  {activeDetail.chartErrors.map((err) => `\n· ${err}`).join("")}
                </div>
              )}
              {detailLoading ? (
                <div className="empty-state">
                  <Loader2 size={18} className="spin" style={{ marginRight: 8 }} /> 차트 파싱 중...
                </div>
              ) : activeDetail && activeDetail.charts.length > 0 && currentChart ? (
                <>
                  <div className="diff-bar">
                    <div className="cat-pills">
                      {activeDetail.charts.map((c, idx) => (
                        <button
                          key={`${c.difficulty}-${c.name}-${idx}`}
                          className={`pill ${idx === selectedChartIdx ? "active" : ""}`}
                          onClick={() => setSelectedChartIdx(idx)}
                        >
                          [{c.difficulty}] {c.name}
                          {c.bmsWarnings.length > 0 ? " · 경고" : ""}
                        </button>
                      ))}
                    </div>
                  </div>
                  <div className="stats-bar">
                    <span>
                      BPM <strong>{currentChart.initialBpm.toFixed(2).replace(/\.?0+$/, "")}</strong>
                      {currentChart.bpmChangeCount > 0 && ` (+변속 ${currentChart.bpmChangeCount})`}
                    </span>
                    <span>
                      노트 <strong>{currentChart.totalNotes}</strong> (탭 {currentChart.tapCount} / 롱{" "}
                      {currentChart.holdCount})
                    </span>
                    <span>
                      길이 <strong>{currentChart.durationSec.toFixed(1)}초</strong>
                    </span>
                    <span>
                      레인 <strong>{currentChart.laneNames.length}</strong> ({currentChart.sampleRate}Hz)
                    </span>
                  </div>
                  {currentChart.bmsWarnings.length > 0 && (
                    <div className="notice-box">{currentChart.bmsWarnings.join("\n")}</div>
                  )}
                  <pre className="bms-viewer">{deferredBmsText}</pre>
                </>
              ) : (
                <div className="empty-state">좌측 목록에서 곡을 선택하면 BMS가 표시됩니다.</div>
              )}
            </div>
          )}

          {activeTab === "raw" && (
            <div className="tab-body">
              {detailLoading ? (
                <div className="empty-state">
                  <Loader2 size={18} className="spin" style={{ marginRight: 8 }} /> 차트 파싱 중...
                </div>
              ) : (
                <>
                  {activeDetail && activeDetail.chartErrors.length > 0 && (
                    <div className="notice-box notice-error">
                      {activeDetail.chartErrors.length}개 차트를 읽지 못했습니다:
                      {activeDetail.chartErrors.map((err) => `\n· ${err}`).join("")}
                    </div>
                  )}
                  {currentChart ? (
                    <pre className="bms-viewer">{deferredRawText}</pre>
                  ) : (
                    <div className="empty-state">표시할 차트 정보가 없습니다.</div>
                  )}
                </>
              )}
            </div>
          )}

          {activeTab === "export" && (
            <div className="tab-body">
              <div className="settings-card">
                <div style={{ fontWeight: 700, display: "flex", alignItems: "center", gap: 6 }}>
                  <FileCode2 size={15} color="#38bdf8" /> 추출 옵션
                </div>
                <div className="check-grid">
                  <label className="check-label">
                    <input
                      type="checkbox"
                      checked={includeBms}
                      onChange={(e) => setIncludeBms(e.target.checked)}
                    />
                    전 난이도 .bms
                  </label>
                  <label className="check-label">
                    <input
                      type="checkbox"
                      checked={includeCover}
                      onChange={(e) => setIncludeCover(e.target.checked)}
                    />
                    커버 cover.png
                  </label>
                  <label className="check-label">
                    <input
                      type="checkbox"
                      checked={includeInfo}
                      onChange={(e) => setIncludeInfo(e.target.checked)}
                    />
                    메타 info.json
                  </label>
                </div>
                <div style={{ display: "flex", flexDirection: "column", gap: 6 }}>
                  <div style={{ fontSize: 12, color: "var(--muted)" }}>
                    음원 포맷 (FSB5 → FFmpeg 변환:{" "}
                    {ffmpegPath ? `감지됨 ${ffmpegPath}` : "FFmpeg 미감지 — 음원 건너뜀"})
                  </div>
                  <div className="check-grid">
                    {["ogg", "mp3", "wav", "flac"].map((fmt) => (
                      <label key={fmt} className="check-label">
                        <input
                          type="checkbox"
                          checked={audioFormats.includes(fmt)}
                          onChange={() => toggleFormat(fmt)}
                        />
                        {fmt.toUpperCase()}
                      </label>
                    ))}
                  </div>
                </div>
                <div style={{ display: "flex", gap: 8 }}>
                  <button
                    className="btn btn-pink"
                    disabled={checkedIds.size === 0 || exporting || loading}
                    onClick={() => runExport(Array.from(checkedIds))}
                  >
                    {exporting ? <Loader2 size={14} className="spin" /> : <Download size={14} />}
                    {exporting && exportProgress
                      ? `추출 중... (${exportProgress.done}/${exportProgress.total})`
                      : `체크된 ${checkedIds.size}곡 일괄 추출`}
                  </button>
                  {lastExportRoot && (
                    <button className="btn" onClick={() => openInExplorer(lastExportRoot)}>
                      <FolderOpen size={14} /> 출력 폴더 열기
                    </button>
                  )}
                </div>
              </div>

              {batchResult && (
                <div className="settings-card">
                  <div style={{ fontWeight: 700 }}>
                    추출 결과: 총 {batchResult.total}곡 (성공 {batchResult.succeeded}, 실패{" "}
                    {batchResult.failed}) — {batchResult.durationMs} ms
                  </div>
                  <table className="result-table">
                    <thead>
                      <tr>
                        <th>곡</th>
                        <th>BMS</th>
                        <th>파일 수</th>
                        <th>상태 / 경고</th>
                      </tr>
                    </thead>
                    <tbody>
                      {batchResultView.rows.map((r, idx) => (
                        <tr key={`${r.songId}-${idx}`}>
                          <td>
                            {r.songId} - {r.title}
                          </td>
                          <td>{r.bmsCount}</td>
                          <td>{r.exportedFiles.length}</td>
                          <td
                            style={{
                              color: r.error
                                ? "var(--red)"
                                : r.warnings.length > 0
                                  ? "var(--amber)"
                                  : "var(--green)",
                            }}
                          >
                            {r.error
                              ? `실패: ${r.error}`
                              : r.warnings.length > 0
                                ? `완료 (경고: ${r.warnings.join(", ")})`
                                : "완료"}
                          </td>
                        </tr>
                      ))}
                    </tbody>
                  </table>
                  {batchResultView.hidden > 0 && (
                    <div style={{ fontSize: 11, color: "var(--muted)", marginTop: 6 }}>
                      전체 {batchResultView.total}건 중 {batchResultView.rows.length}건 표시 (실패 항목 우선, 나머지 {batchResultView.hidden}건 생략)
                    </div>
                  )}
                </div>
              )}
            </div>
          )}
        </section>
      </main>

      <footer className="statusbar">
        <span>{status}</span>
        <span>
          {bundlePath ? `번들: ${bundlePath.split(/[\\/]/).pop()}` : "번들 미로드"}
          {scanMs !== null ? ` · 인덱싱 ${scanMs} ms` : ""}
        </span>
      </footer>
    </div>
  );
}
