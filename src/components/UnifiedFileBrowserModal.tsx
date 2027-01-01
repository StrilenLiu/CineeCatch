import React, { useEffect, useMemo, useState } from "react";
import { createPortal } from "react-dom";
import {
  ArrowLeft,
  ArrowUp,
  Check,
  CheckSquare,
  Download,
  FileText,
  Folder,
  FolderOpen,
  HardDrive,
  Home,
  Image as ImageIcon,
  Monitor,
  RefreshCw,
  Search,
  Square,
  X,
} from "lucide-react";
import type {
  FsBrowserEntry,
  FsQuickRoot,
  LangCode,
  StagedPathsSummary,
} from "../types";
import {
  getFsQuickRoots,
  listFsEntries,
  summarizeStagedPaths,
} from "../services/tauriBridge";

interface UnifiedFileBrowserModalProps {
  open: boolean;
  lang: LangCode;
  onClose: () => void;
  onConfirm: (selectedPaths: string[]) => void;
}

function formatEntrySize(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  if (bytes < 1024 * 1024 * 1024)
    return `${(bytes / (1024 * 1024)).toFixed(2)} MB`;
  return `${(bytes / (1024 * 1024 * 1024)).toFixed(2)} GB`;
}

export const UnifiedFileBrowserModal: React.FC<
  UnifiedFileBrowserModalProps
> = ({ open, lang, onClose, onConfirm }) => {
  const isZh = lang === "zh";
  const [roots, setRoots] = useState<FsQuickRoot[]>([]);
  const [currentPath, setCurrentPath] = useState("");
  const [pathInput, setPathInput] = useState("");
  const [parentPath, setParentPath] = useState<string | null>(null);
  const [entries, setEntries] = useState<FsBrowserEntry[]>([]);
  const [loading, setLoading] = useState(false);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);
  const [filterText, setFilterText] = useState("");
  const [navHistory, setNavHistory] = useState<string[]>([]);
  const [selectedMap, setSelectedMap] = useState<Map<string, FsBrowserEntry>>(
    new Map()
  );
  const [selectionSizeSummary, setSelectionSizeSummary] =
    useState<StagedPathsSummary | null>(null);

  const navigateTo = async (targetPath: string, pushHistory = true) => {
    setLoading(true);
    setErrorMsg(null);
    try {
      const listing = await listFsEntries(targetPath);
      if (pushHistory && currentPath && currentPath !== listing.current_path) {
        setNavHistory((prev) => [...prev.slice(-24), currentPath]);
      }
      setCurrentPath(listing.current_path);
      setPathInput(listing.current_path);
      setParentPath(listing.parent_path);
      setEntries(listing.entries);
      setFilterText("");
    } catch (err) {
      setErrorMsg(String(err));
    } finally {
      setLoading(false);
    }
  };

  useEffect(() => {
    if (!open) return;
    setSelectedMap(new Map());
    setNavHistory([]);
    setFilterText("");
    setErrorMsg(null);
    let lastDir = "";
    try {
      lastDir = localStorage.getItem("cineecatch_unified_browser_last_dir_v1") || "";
    } catch {
      // ignore
    }
    getFsQuickRoots()
      .then((rs) => {
        setRoots(rs);
        const startDir = lastDir || rs[0]?.path || "";
        void navigateTo(startDir, false);
      })
      .catch(() => {
        void navigateTo(lastDir, false);
      });
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [open]);

  useEffect(() => {
    if (!open) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.isComposing) return;
      if (e.key === "Escape") {
        e.preventDefault();
        e.stopPropagation();
        onClose();
      } else if (e.key === "Enter") {
        const tag = (document.activeElement as HTMLElement | null)?.tagName?.toUpperCase();
        if (tag === "INPUT" || tag === "TEXTAREA" || tag === "BUTTON") return;
        if (selectedMap.size > 0) {
          e.preventDefault();
          e.stopPropagation();
          handleConfirm();
        }
      }
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  });

  const filteredEntries = useMemo(() => {
    const q = filterText.trim().toLowerCase();
    if (!q) return entries;
    return entries.filter((e) => e.name.toLowerCase().includes(q));
  }, [entries, filterText]);

  const selectedCounts = useMemo(() => {
    let files = 0;
    let folders = 0;
    let knownFileBytes = 0;
    for (const item of selectedMap.values()) {
      if (item.is_dir) folders++;
      else {
        files++;
        knownFileBytes += item.size_bytes || 0;
      }
    }
    return { files, folders, total: files + folders, knownFileBytes };
  }, [selectedMap]);

  useEffect(() => {
    if (!open || selectedMap.size === 0) {
      setSelectionSizeSummary(null);
      return;
    }
    let cancelled = false;
    const paths = Array.from(selectedMap.keys());
    const timer = window.setTimeout(() => {
      summarizeStagedPaths(paths)
        .then((sum) => {
          if (!cancelled) setSelectionSizeSummary(sum);
        })
        .catch(() => {});
    }, 120);
    return () => {
      cancelled = true;
      window.clearTimeout(timer);
    };
  }, [open, selectedMap]);

  if (!open) return null;

  const toggleSelect = (entry: FsBrowserEntry) => {
    setSelectedMap((prev) => {
      const next = new Map(prev);
      if (next.has(entry.path)) {
        next.delete(entry.path);
      } else {
        next.set(entry.path, entry);
      }
      return next;
    });
  };

  const handleSelectAllVisible = () => {
    setSelectedMap((prev) => {
      const next = new Map(prev);
      const allSelected =
        filteredEntries.length > 0 &&
        filteredEntries.every((e) => next.has(e.path));
      if (allSelected) {
        for (const e of filteredEntries) next.delete(e.path);
      } else {
        for (const e of filteredEntries) next.set(e.path, e);
      }
      return next;
    });
  };

  const handleConfirm = () => {
    const paths = Array.from(selectedMap.keys());
    if (paths.length === 0) return;
    try {
      if (currentPath) {
        localStorage.setItem(
          "cineecatch_unified_browser_last_dir_v1",
          currentPath
        );
      }
    } catch {
      // ignore
    }
    onConfirm(paths);
    onClose();
  };

  const localizeRootLabel = (r: FsQuickRoot) => {
    if (!isZh) return r.label;
    switch (r.kind) {
      case "desktop":
        return "桌面";
      case "documents":
        return "文档";
      case "downloads":
        return "下载";
      case "pictures":
        return "图片";
      case "home":
        return "主目录";
      default:
        return r.label;
    }
  };

  const renderRootIcon = (kind: string) => {
    switch (kind) {
      case "desktop":
        return <Monitor size={14} />;
      case "documents":
        return <FileText size={14} />;
      case "downloads":
        return <Download size={14} />;
      case "pictures":
        return <ImageIcon size={14} />;
      case "home":
        return <Home size={14} />;
      default:
        return <HardDrive size={14} />;
    }
  };

  const allVisibleSelected =
    filteredEntries.length > 0 &&
    filteredEntries.every((e) => selectedMap.has(e.path));

  return createPortal(
    <div className="modal-backdrop">
      <div
        className="glass-card unified-browser-modal"
        onClick={(e) => e.stopPropagation()}
      >
        <div className="card-header-bar settings-modal-header">
          <h3>
            <FolderOpen size={18} className="accent-icon" />{" "}
            {isZh
              ? "选择文件或文件夹（支持同时单选 / 多选）"
              : "Select Files & Folders (Single / Multi-Select)"}
          </h3>
          <button className="btn btn-sm btn-ghost" onClick={onClose}>
            <X size={16} />
          </button>
        </div>

        {/* Navigation & Search Toolbar */}
        <div className="unified-browser-toolbar">
          <button
            className="btn btn-sm btn-outline"
            disabled={navHistory.length === 0}
            title={isZh ? "返回上一级历史" : "Back"}
            onClick={() => {
              const prev = navHistory[navHistory.length - 1];
              if (!prev) return;
              setNavHistory((h) => h.slice(0, -1));
              void navigateTo(prev, false);
            }}
          >
            <ArrowLeft size={14} />
          </button>
          <button
            className="btn btn-sm btn-outline"
            disabled={!parentPath}
            title={isZh ? "向上一级目录" : "Up"}
            onClick={() => parentPath && void navigateTo(parentPath)}
          >
            <ArrowUp size={14} />
          </button>
          <button
            className="btn btn-sm btn-outline"
            title={isZh ? "刷新" : "Refresh"}
            onClick={() => void navigateTo(currentPath, false)}
          >
            <RefreshCw size={14} />
          </button>
          <input
            type="text"
            className="unified-browser-path-input"
            value={pathInput}
            onChange={(e) => setPathInput(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Enter" && pathInput.trim()) {
                void navigateTo(pathInput.trim());
              }
            }}
          />
          <div className="unified-browser-search-wrap">
            <Search size={13} className="unified-browser-search-icon" />
            <input
              type="text"
              placeholder={isZh ? "筛选..." : "Filter..."}
              value={filterText}
              onChange={(e) => setFilterText(e.target.value)}
            />
          </div>
        </div>

        {/* Main Split Body: Quick Roots Sidebar + File/Folder Table */}
        <div className="unified-browser-body">
          <aside className="unified-browser-sidebar">
            {roots.map((r) => (
              <button
                key={r.path}
                type="button"
                className={`unified-root-btn ${
                  currentPath.toLowerCase() === r.path.toLowerCase()
                    ? "active"
                    : ""
                }`}
                title={r.path}
                onClick={() => void navigateTo(r.path)}
              >
                {renderRootIcon(r.kind)}
                <span>{localizeRootLabel(r)}</span>
              </button>
            ))}
          </aside>

          <div className="unified-browser-list-wrap">
            <div className="unified-browser-list-head">
              <button
                type="button"
                className="unified-check-head-btn"
                onClick={handleSelectAllVisible}
              >
                {allVisibleSelected ? (
                  <CheckSquare size={14} className="accent-icon" />
                ) : (
                  <Square size={14} />
                )}
                <span>{isZh ? "名称（双击文件夹进入）" : "Name (Double-click folder to open)"}</span>
              </button>
              <span className="unified-col-size">{isZh ? "大小" : "Size"}</span>
              <span className="unified-col-date">{isZh ? "修改时间" : "Modified"}</span>
            </div>

            <div className="unified-browser-list">
              {loading ? (
                <p className="muted-text" style={{ padding: 16 }}>
                  {isZh ? "正在读取目录..." : "Loading folder..."}
                </p>
              ) : errorMsg ? (
                <p
                  className="muted-text"
                  style={{ padding: 16, color: "#f87171" }}
                >
                  {errorMsg}
                </p>
              ) : filteredEntries.length === 0 ? (
                <p className="muted-text" style={{ padding: 16 }}>
                  {isZh ? "此目录为空" : "Empty folder"}
                </p>
              ) : (
                filteredEntries.map((entry) => {
                  const checked = selectedMap.has(entry.path);
                  return (
                    <div
                      key={entry.path}
                      className={`unified-entry-row ${checked ? "selected" : ""}`}
                      onClick={() => toggleSelect(entry)}
                      onDoubleClick={() => {
                        if (entry.is_dir) {
                          // Double-clicking a folder enters it cleanly (undo toggle if needed)
                          setSelectedMap((prev) => {
                            const next = new Map(prev);
                            next.delete(entry.path);
                            return next;
                          });
                          void navigateTo(entry.path);
                        }
                      }}
                    >
                      <span
                        className="unified-entry-check"
                        onClick={(e) => {
                          e.stopPropagation();
                          toggleSelect(entry);
                        }}
                      >
                        {checked ? (
                          <CheckSquare size={15} className="accent-icon" />
                        ) : (
                          <Square size={15} />
                        )}
                      </span>
                      <span className="unified-entry-icon">
                        {entry.is_dir ? (
                          <Folder size={15} className="folder-icon" />
                        ) : (
                          <FileText size={15} />
                        )}
                      </span>
                      <span className="unified-entry-name" title={entry.path}>
                        {entry.name}
                      </span>
                      <span className="unified-col-size">
                        {entry.is_dir
                          ? isZh
                            ? "文件夹"
                            : "Folder"
                          : formatEntrySize(entry.size_bytes)}
                      </span>
                      <span className="unified-col-date">{entry.modified}</span>
                    </div>
                  );
                })
              )}
            </div>
          </div>
        </div>

        {/* Footer */}
        <div className="unified-browser-footer">
          <div className="unified-browser-summary">
            {selectedCounts.total === 0 ? (
              <span className="muted-text">
                {isZh
                  ? "勾选任意文件和/或文件夹，可跨目录多选"
                  : "Check any files and/or folders (even across directories)"}
              </span>
            ) : (
              <span>
                {(() => {
                  const totalBytes =
                    selectionSizeSummary?.total_bytes ??
                    selectedCounts.knownFileBytes;
                  const totalFiles =
                    selectionSizeSummary?.total_files ?? selectedCounts.files;
                  const sizeText = formatEntrySize(totalBytes);
                  if (isZh) {
                    return selectedCounts.folders > 0
                      ? `已选 ${selectedCounts.total} 项（${selectedCounts.folders} 个文件夹、共含 ${totalFiles} 个文件，${sizeText}）`
                      : `已选 ${selectedCounts.total} 个文件，共 ${sizeText}`;
                  }
                  return selectedCounts.folders > 0
                    ? `Selected ${selectedCounts.total} (${selectedCounts.folders} folder(s), ${totalFiles} files, ${sizeText})`
                    : `Selected ${selectedCounts.total} file(s), ${sizeText}`;
                })()}
              </span>
            )}
            {selectedCounts.total > 0 && (
              <button
                type="button"
                className="btn btn-sm btn-ghost"
                onClick={() => setSelectedMap(new Map())}
              >
                {isZh ? "清空已选" : "Clear"}
              </button>
            )}
          </div>
          <div className="unified-browser-footer-actions">
            <button className="btn btn-outline" onClick={onClose}>
              <X size={14} /> {isZh ? "取消" : "Cancel"}
            </button>
            <button
              className="btn btn-primary"
              disabled={selectedCounts.total === 0}
              onClick={handleConfirm}
            >
              <Check size={14} />{" "}
              {isZh
                ? `确认添加 (${selectedCounts.total})`
                : `Confirm (${selectedCounts.total})`}
            </button>
          </div>
        </div>
      </div>
    </div>,
    document.body
  );
};
