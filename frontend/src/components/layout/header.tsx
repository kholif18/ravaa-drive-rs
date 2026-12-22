
import { useState, useRef, useEffect } from "react";
import { useNavigate } from "react-router-dom";
import { useAuth } from "@/auth";
import { Search, Grid, List, Upload, FolderPlus, FileText, FileSpreadsheet, Presentation, LogOut, X, ArrowUpDown, Check, Sun, Moon, PanelLeftClose, PanelLeftOpen, User } from "lucide-react";
import type { OfficeTemplateKind } from "@/lib/office-templates";
import { cn, formatFileSize } from "@/lib/utils";
import { getJson, postJson } from "@/lib/api";
import { SearchDropdown } from "@/components/drive/search-dropdown";
import { useTheme } from "@/components/providers/theme-provider";
import { useSidebar } from "@/components/providers/sidebar-provider";

export type SortOption = 
  | "name-asc" | "name-desc" 
  | "date-newest" | "date-oldest" 
  | "size-largest" | "size-smallest"
  | "type";

interface SortConfig {
  value: SortOption;
  label: string;
}

export const SORT_OPTIONS: SortConfig[] = [
  { value: "name-asc", label: "Name A-Z" },
  { value: "name-desc", label: "Name Z-A" },
  { value: "date-newest", label: "Newest first" },
  { value: "date-oldest", label: "Oldest first" },
  { value: "size-largest", label: "Largest first" },
  { value: "size-smallest", label: "Smallest first" },
  { value: "type", label: "Type" },
];

interface HeaderProps {
  title: string;
  viewMode?: "grid" | "list";
  onViewModeChange?: (mode: "grid" | "list") => void;
  onUpload?: () => void;
  onUploadFolder?: () => void;
  onCreateFolder?: () => void;
  onCreateTextFile?: () => void;
  onCreateOfficeFile?: (kind: OfficeTemplateKind) => void;
  showActions?: boolean;
  sortBy?: SortOption;
  onSortChange?: (sort: SortOption) => void;
  user?: {
    fullName: string | null;
    avatarPath?: string | null;
    email: string;
    role: string;
    storageLimit?: string;
    storageUsed?: string;
  } | null;
  // For Notes/Todos pages that want to reuse Drive header with custom search
  customSearchValue?: string;
  onCustomSearchChange?: (value: string) => void;
  customSearchPlaceholder?: string;
  customRight?: React.ReactNode;
}

export function Header({
  title,
  viewMode = "grid",
  onViewModeChange,
  onUpload,
  onUploadFolder,
  onCreateFolder,
  onCreateTextFile,
  onCreateOfficeFile,
  showActions = true,
  sortBy = "name-asc",
  onSortChange,
  user: propUser,
  customSearchValue,
  onCustomSearchChange,
  customSearchPlaceholder,
  customRight,
}: HeaderProps) {
  const { theme, toggleTheme } = useTheme();
  const { collapsed: sidebarCollapsed, toggleSidebar } = useSidebar();
  const [fetchedUser, setFetchedUser] = useState<HeaderProps["user"]>(null);
  useEffect(() => {
    if (propUser) return;
    getJson<{ data: { user: any } }>("/api/auth/me").then(d=>{ if(d) setFetchedUser(d.data.user); }).catch(()=>{});
  }, [propUser]);
  const user = propUser ?? fetchedUser;
  const [searchQuery, setSearchQuery] = useState("");
  const [showSearch, setShowSearch] = useState(false);
  const isCustomSearch = onCustomSearchChange !== undefined;
  const effectiveSearchQuery = isCustomSearch ? (customSearchValue ?? "") : searchQuery;
  const setEffectiveSearchQuery = isCustomSearch ? onCustomSearchChange! : setSearchQuery;
  const effectivePlaceholder = customSearchPlaceholder || "Search files and folders...";
  const [showUserMenu, setShowUserMenu] = useState(false);
  const [showUploadMenu, setShowUploadMenu] = useState(false);
  const [showSortMenu, setShowSortMenu] = useState(false);
  const menuRef = useRef<HTMLDivElement>(null);
  const uploadMenuRef = useRef<HTMLDivElement>(null);
  const desktopSearchRef = useRef<HTMLDivElement>(null);
  const mobileSearchRef = useRef<HTMLDivElement>(null);
  const sortRef = useRef<HTMLDivElement>(null);
  const navigate = useNavigate();
  // Pengganti router.refresh() Next — AuthProvider baca ulang sesi setelah
  // cookie dihapus server.
  const { refresh } = useAuth();

  useEffect(() => {
    const handleClickOutside = (e: MouseEvent) => {
      if (menuRef.current && !menuRef.current.contains(e.target as Node)) {
        setShowUserMenu(false);
      }
      if (uploadMenuRef.current && !uploadMenuRef.current.contains(e.target as Node)) {
        setShowUploadMenu(false);
      }
      const inDesktopSearch =
        desktopSearchRef.current && desktopSearchRef.current.contains(e.target as Node);
      const inMobileSearch =
        mobileSearchRef.current && mobileSearchRef.current.contains(e.target as Node);
      if (!inDesktopSearch && !inMobileSearch) {
        setShowSearch(false);
      }
      if (sortRef.current && !sortRef.current.contains(e.target as Node)) {
        setShowSortMenu(false);
      }
    };
    document.addEventListener("mousedown", handleClickOutside);
    return () => document.removeEventListener("mousedown", handleClickOutside);
  }, []);

  useEffect(() => {
    const handleKeyDown = (e: KeyboardEvent) => {
      if ((e.metaKey || e.ctrlKey) && e.key === "k") {
        e.preventDefault();
        setShowSearch(true);
      }
    };
    window.addEventListener("keydown", handleKeyDown);
    return () => window.removeEventListener("keydown", handleKeyDown);
  }, []);

  const handleLogout = async () => {
    await postJson("/api/auth/logout", {}).catch(() => undefined);
    navigate("/login");
    void refresh();
  };

  const currentSortLabel = SORT_OPTIONS.find((o) => o.value === sortBy)?.label || "Sort";

  const isDark = theme === "dark";

  return (
    <div className="flex flex-col flex-shrink-0">
    <div
      className={cn(
        "h-12 border-b backdrop-blur-md flex items-center gap-2 px-3 md:px-4 relative z-50",
        isDark
          ? "border-white/[0.03]/30 bg-[#141414]/50"
          : "border-slate-200/50 bg-white/50"
      )}
    >
      {/* Sidebar Toggle — desktop only; mobile uses the bottom nav */}
      <button
        onClick={toggleSidebar}
        title={sidebarCollapsed ? "Expand sidebar" : "Collapse sidebar"}
        className={cn(
          "h-[30px] w-[30px] items-center justify-center rounded-lg transition-colors flex-shrink-0",
          "hidden md:flex",
          isDark
            ? "text-zinc-300 hover:bg-[#1A1A1A]/80 hover:text-white"
            : "text-slate-600 hover:bg-slate-100 hover:text-slate-900"
        )}
      >
        {sidebarCollapsed ? <PanelLeftOpen className="w-4 h-4" /> : <PanelLeftClose className="w-4 h-4" />}
      </button>

      <h1
        className={cn(
          "text-sm md:text-base font-semibold truncate shrink-0",
          isDark ? "text-white" : "text-slate-900"
        )}
      >
        {title}
      </h1>

      {/* Global search — centered like Notes */}
      <div className="hidden md:flex flex-1 justify-center max-w-md mx-auto" ref={desktopSearchRef}>
        <div
          role="button"
          tabIndex={0}
          onClick={() => setShowSearch(true)}
          onKeyDown={(e) => {
            if (e.key === "Enter" || e.key === " ") {
              e.preventDefault();
              setShowSearch(true);
            }
          }}
          className={cn(
            "h-[30px] w-full flex items-center gap-2 pl-8 pr-3 text-sm rounded-lg transition-colors text-left cursor-text relative",
              showSearch
                ? isDark
                  ? "bg-[#232323]/80 border border-white/[0.04]/50 text-white"
                  : "bg-white border border-slate-300 text-slate-900"
              : isDark
              ? "bg-[#1A1A1A]/80 border border-white/[0.03]/50 text-zinc-400 hover:bg-[#232323]/80"
              : "bg-slate-100 border border-slate-200 text-zinc-500 hover:bg-slate-200"
          )}
        >
          <Search className="w-3.5 h-3.5 absolute left-2.5 top-1/2 -translate-y-1/2 pointer-events-none" />
          {showSearch ? (
            <input
              ref={(el) => {
                if (el) el.focus();
              }}
              type="text"
              placeholder={effectivePlaceholder}
              value={effectiveSearchQuery}
              onChange={(e) => setEffectiveSearchQuery(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === "Escape") {
                  setShowSearch(false);
                  setEffectiveSearchQuery("");
                }
              }}
              className={cn(
                "flex-1 bg-transparent placeholder-zinc-500 focus:outline-none text-sm",
                isDark ? "text-white" : "text-slate-900"
              )}
            />
          ) : (
            <span>Search...</span>
          )}
          {showSearch && effectiveSearchQuery && (
            <button
              onClick={(e) => {
                e.stopPropagation();
                setEffectiveSearchQuery("");
              }}
              aria-label="Clear search"
              className={cn(
                "flex-shrink-0",
                isDark ? "text-zinc-300 hover:text-white" : "text-slate-500 hover:text-slate-900"
              )}
            >
              <X className="w-3.5 h-3.5" />
            </button>
          )}
        </div>
        {showSearch && !isCustomSearch && (
          <SearchDropdown
            query={effectiveSearchQuery}
            onQueryChange={setEffectiveSearchQuery}
            onClose={() => {
              setShowSearch(false);
              setEffectiveSearchQuery("");
            }}
          />
        )}
      </div>

      <div className="flex items-center gap-1.5 md:gap-2 ml-auto shrink-0">
        {customRight && <div className="hidden sm:flex items-center gap-1.5">{customRight}</div>}
        {/* Search — mobile icon button (opens a full-width overlay) */}
        <button
          onClick={() => setShowSearch(true)}
          aria-label="Search"
          className={cn(
            "md:hidden h-[30px] w-[30px] flex items-center justify-center rounded-lg transition-colors flex-shrink-0",
            isDark
              ? "text-zinc-300 hover:bg-[#1A1A1A]/80 hover:text-white"
              : "text-slate-600 hover:bg-slate-100 hover:text-slate-900"
          )}
        >
          <Search className="w-4 h-4" />
        </button>

        {/* Sort Dropdown — rendered whenever the page supports sorting,
            independent of showActions (recent/starred/shared/trash also sort) */}
        {onSortChange && (
          <div className="relative hidden md:block" ref={sortRef}>
            <button
              onClick={() => setShowSortMenu(!showSortMenu)}
              className={cn(
                "h-[30px] flex items-center gap-1.5 px-2.5 text-xs rounded-lg transition-colors border",
                isDark
                  ? "bg-[#1A1A1A]/80 hover:bg-[#232323] text-zinc-200 border-white/[0.03]/50"
                  : "bg-slate-100 hover:bg-slate-200 text-slate-700 border-slate-200"
              )}
              title="Sort"
            >
              <ArrowUpDown className="w-3.5 h-3.5" />
              <span className="hidden sm:inline">{currentSortLabel}</span>
            </button>
            {showSortMenu && (
              <div
                className={cn(
                  "absolute right-0 top-full mt-1 w-44 rounded-lg shadow-xl z-50 py-1 border",
                  isDark
                    ? "bg-[#1A1A1A] border-white/[0.03]"
                    : "bg-white border-slate-200"
                )}
              >
                {SORT_OPTIONS.map((option) => (
                  <button
                    key={option.value}
                    onClick={() => {
                      onSortChange(option.value);
                      setShowSortMenu(false);
                    }}
                      className={cn(
                        "w-full px-3 py-1.5 text-left text-xs flex items-center justify-between",
                        isDark
                          ? "text-zinc-200 hover:bg-[#232323] hover:text-white"
                          : "text-slate-700 hover:bg-slate-100 hover:text-slate-900"
                      )}
                  >
                    <span>{option.label}</span>
                    {sortBy === option.value && (
                      <Check className="w-3.5 h-3.5 text-blue-400" />
                    )}
                  </button>
                ))}
              </div>
            )}
          </div>
        )}

        {/* View Mode Toggle — rendered whenever the page supports it,
            hidden on small phones to keep the header compact */}
        {onViewModeChange && (
          <div
            className={cn(
              "hidden sm:flex items-center h-[30px] rounded-lg p-0.5 border",
              isDark
                ? "bg-[#1A1A1A]/80 border-white/[0.03]/50"
                : "bg-slate-100 border-slate-200"
            )}
          >
            <button
              onClick={() => onViewModeChange("grid")}
              className={cn(
                "w-[26px] h-[26px] flex items-center justify-center rounded-md transition-colors",
                viewMode === "grid"
                  ? isDark
                    ? "bg-[#232323] text-white"
                    : "bg-white text-slate-900 shadow-sm"
                  : isDark
                  ? "text-zinc-400 hover:text-slate-900"
                  : "text-zinc-500 hover:text-slate-900"
              )}
              title="Grid view"
            >
              <Grid className="w-3.5 h-3.5" />
            </button>
            <button
              onClick={() => onViewModeChange("list")}
              className={cn(
                "w-[26px] h-[26px] flex items-center justify-center rounded-md transition-colors",
                viewMode === "list"
                  ? isDark
                    ? "bg-[#232323] text-white"
                    : "bg-white text-slate-900 shadow-sm"
                  : isDark
                  ? "text-zinc-400 hover:text-slate-900"
                  : "text-zinc-500 hover:text-slate-900"
              )}
              title="List view"
            >
              <List className="w-3.5 h-3.5" />
            </button>
          </div>
        )}

        {showActions && (
          <>
            {/* Create Folder */}
            {onCreateFolder && (
              <button
                onClick={onCreateFolder}
                className={cn(
                  "hidden sm:flex h-[30px] items-center gap-1.5 px-3 text-sm rounded-lg transition-colors border",
                  isDark
                    ? "bg-[#1A1A1A]/80 hover:bg-[#232323] text-white border-white/[0.03]/50"
                    : "bg-slate-100 hover:bg-slate-200 text-slate-900 border-slate-200"
                )}
              >
                <FolderPlus className="w-3.5 h-3.5" />
                <span className="hidden md:inline">New Folder</span>
              </button>
            )}

            {/* Mobile create folder button */}
            {onCreateFolder && (
              <button
                onClick={onCreateFolder}
                className={cn(
                  "sm:hidden h-[30px] flex items-center justify-center",
                  isDark ? "text-zinc-400 hover:text-slate-900" : "text-zinc-500 hover:text-slate-900"
                )}
                title="New Folder"
              >
                <FolderPlus className="w-4 h-4" />
              </button>
            )}

            {/* Upload */}
            {onUpload && (
              <div className="relative" ref={uploadMenuRef}>
                <div className="flex h-[30px]">
                  <button
                    onClick={onUpload}
                    className="flex items-center gap-1.5 px-2.5 md:px-3 text-sm bg-blue-600 hover:bg-blue-700 text-white rounded-l-lg transition-colors"
                  >
                    <Upload className="w-3.5 h-3.5" />
                    <span className="hidden sm:inline">Upload</span>
                  </button>
                  <button
                    onClick={() => setShowUploadMenu(!showUploadMenu)}
                    className="px-1.5 text-sm bg-blue-600 hover:bg-blue-700 text-white rounded-r-lg border-l border-blue-500 transition-colors"
                  >
                    <svg className="w-3 h-3" fill="none" stroke="currentColor" viewBox="0 0 24 24">
                      <path strokeLinecap="round" strokeLinejoin="round" strokeWidth={2} d="M19 9l-7 7-7-7" />
                    </svg>
                  </button>
                </div>
                {showUploadMenu && (
                  <div
                    className={cn(
"absolute right-0 top-full mt-1 w-52 rounded-lg shadow-xl z-50 py-1 border",
                      isDark
                        ? "bg-[#1A1A1A] border-white/[0.03]"
                        : "bg-white border-slate-200"
                    )}
                  >
                    <button
                      onClick={() => {
                        onUpload();
                        setShowUploadMenu(false);
                      }}
                      className={cn(
                        "w-full px-3 py-2 text-left text-sm flex items-center gap-2",
                        isDark
                          ? "text-zinc-300 hover:bg-[#232323]"
                          : "text-slate-700 hover:bg-slate-100"
                      )}
                    >
                      <Upload className="w-4 h-4" />
                      Upload Files
                    </button>
                    {onUploadFolder && (
                      <button
                        onClick={() => {
                          onUploadFolder();
                          setShowUploadMenu(false);
                        }}
                        className={cn(
                          "w-full px-3 py-2 text-left text-sm flex items-center gap-2",
                          isDark
                            ? "text-zinc-300 hover:bg-[#232323]"
                            : "text-slate-700 hover:bg-slate-100"
                        )}
                      >
                        <svg className="w-4 h-4" fill="none" stroke="currentColor" viewBox="0 0 24 24">
                          <path strokeLinecap="round" strokeLinejoin="round" strokeWidth={2} d="M3 7v10a2 2 0 002 2h14a2 2 0 002-2V9a2 2 0 00-2-2h-6l-2-2H5a2 2 0 00-2 2z" />
                        </svg>
                        Upload Folder
                      </button>
                    )}
                    {onCreateTextFile && (
                      <>
                        <div className={cn("my-1 border-t", isDark ? "border-white/[0.03]" : "border-slate-200")} />
                        <button
                          onClick={() => {
                            onCreateTextFile();
                            setShowUploadMenu(false);
                          }}
                          className={cn(
                            "w-full px-3 py-2 text-left text-sm flex items-center gap-2",
                            isDark
                              ? "text-zinc-300 hover:bg-[#232323]"
                              : "text-slate-700 hover:bg-slate-100"
                          )}
                        >
                          <FileText className="w-4 h-4" />
                          New Text File
                        </button>
                      </>
                    )}
                    {onCreateOfficeFile && (
                      <>
                        <div className={cn("my-1 border-t", isDark ? "border-white/[0.03]" : "border-slate-200")} />
                        <button
                          onClick={() => {
                            onCreateOfficeFile("word");
                            setShowUploadMenu(false);
                          }}
                          className={cn(
                            "w-full px-3 py-2 text-left text-sm flex items-center gap-2",
                            isDark
                              ? "text-zinc-300 hover:bg-[#232323]"
                              : "text-slate-700 hover:bg-slate-100"
                          )}
                        >
                          <FileText className="w-4 h-4 text-blue-400" />
                          New Word Document
                        </button>
                        <button
                          onClick={() => {
                            onCreateOfficeFile("spreadsheet");
                            setShowUploadMenu(false);
                          }}
                          className={cn(
                            "w-full px-3 py-2 text-left text-sm flex items-center gap-2",
                            isDark
                              ? "text-zinc-300 hover:bg-[#232323]"
                              : "text-slate-700 hover:bg-slate-100"
                          )}
                        >
                          <FileSpreadsheet className="w-4 h-4 text-green-400" />
                          New Spreadsheet
                        </button>
                        <button
                          onClick={() => {
                            onCreateOfficeFile("presentation");
                            setShowUploadMenu(false);
                          }}
                          className={cn(
                            "w-full px-3 py-2 text-left text-sm flex items-center gap-2",
                            isDark
                              ? "text-zinc-300 hover:bg-[#232323]"
                              : "text-slate-700 hover:bg-slate-100"
                          )}
                        >
                          <Presentation className="w-4 h-4 text-orange-400" />
                          New Presentation
                        </button>
                      </>
                    )}
                  </div>
                )}
              </div>
            )}
          </>
        )}

        {/* Theme Toggle */}
        <button
          onClick={toggleTheme}
          title={isDark ? "Switch to light mode" : "Switch to dark mode"}
          className={cn(
            "h-[30px] w-[30px] flex items-center justify-center rounded-lg transition-colors",
            isDark
              ? "text-zinc-400 hover:bg-[#1A1A1A]/80 hover:text-white"
              : "text-zinc-500 hover:bg-slate-100 hover:text-slate-900"
          )}
        >
          {isDark ? <Sun className="w-4 h-4" /> : <Moon className="w-4 h-4" />}
        </button>

        {/* User Menu */}
        {user && (
          <div className="relative" ref={menuRef}>
            <button
              onClick={() => setShowUserMenu(!showUserMenu)}
              className={cn(
                "w-[30px] h-[30px] rounded-full flex items-center justify-center text-white text-xs font-semibold overflow-hidden",
                user.avatarPath ? "bg-transparent" : "bg-gradient-to-br from-green-500 to-teal-600"
              )}
            >
              {user.avatarPath ? (
                <img
                  src={user.avatarPath}
                  alt="Avatar"
                  className="w-full h-full object-cover"
                />
              ) : user.fullName ? (
                user.fullName.charAt(0).toUpperCase()
              ) : (
                user.email.charAt(0).toUpperCase()
              )}
            </button>

            {showUserMenu && (
              <div
                className={cn(
                  "absolute right-0 top-10 w-56 rounded-lg shadow-xl z-50 py-1 border",
                  isDark
                    ? "bg-[#1A1A1A] border-white/[0.03]"
                    : "bg-white border-slate-200"
                )}
              >
                <div
                  className={cn(
                    "px-3 py-2 border-b",
                    isDark ? "border-white/[0.03]" : "border-slate-200"
                  )}
                >
                  <p
                    className={cn(
                      "text-sm font-medium truncate",
                      isDark ? "text-white" : "text-slate-900"
                    )}
                  >
                    {user.fullName || "User"}
                  </p>
                  <p
                    className={cn(
                      "text-xs truncate",
                      isDark ? "text-zinc-400" : "text-zinc-500"
                    )}
                  >
                    {user.email}
                  </p>
                </div>
                <a
                  href="/drive/profile"
                  className={cn(
                    "w-full px-3 py-2 text-left text-sm flex items-center gap-2",
                    isDark
                      ? "text-zinc-300 hover:bg-[#232323]"
                      : "text-slate-700 hover:bg-slate-100"
                  )}
                  onClick={() => setShowUserMenu(false)}
                >
                  <User className="w-4 h-4" />
                  My Profile
                </a>
                <button
                  onClick={handleLogout}
                  className={cn(
                    "w-full px-3 py-2 text-left text-sm flex items-center gap-2",
                    isDark
                      ? "text-zinc-300 hover:bg-[#232323]"
                      : "text-slate-700 hover:bg-slate-100"
                  )}
                >
                  <LogOut className="w-4 h-4" />
                  Logout
                </button>
              </div>
            )}
          </div>
        )}
      </div>

      {/* Mobile search overlay — full-width bar below the header */}
      {showSearch && (
        <div
          ref={mobileSearchRef}
          className={cn(
            "md:hidden absolute inset-x-0 top-0 z-10 flex h-12 items-center gap-2 border-b px-3",
            isDark ? "bg-[#141414] border-white/[0.03]" : "bg-white border-slate-200"
          )}
        >
          <Search className="w-4 h-4 shrink-0" />
          <input
            autoFocus
            type="text"
            placeholder={effectivePlaceholder}
            value={effectiveSearchQuery}
            onChange={(e) => setEffectiveSearchQuery(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Escape") {
                setShowSearch(false);
                setEffectiveSearchQuery("");
              }
            }}
            className={cn(
              "flex-1 min-w-0 bg-transparent text-sm focus:outline-none",
              isDark
                ? "text-white placeholder-zinc-500"
                : "text-slate-900 placeholder-zinc-400"
            )}
          />
          {effectiveSearchQuery && (
            <button
              onClick={() => setEffectiveSearchQuery("")}
              aria-label="Clear search"
              className={cn(
                "shrink-0 rounded-lg p-1",
                isDark
                  ? "text-zinc-400 hover:text-slate-900"
                  : "text-zinc-500 hover:text-slate-900 hover:bg-slate-100"
              )}
            >
              <X className="w-4 h-4" />
            </button>
          )}
          <button
            onClick={() => {
              setShowSearch(false);
              setEffectiveSearchQuery("");
            }}
            aria-label="Close search"
            className={cn(
              "shrink-0 rounded-lg p-1",
              isDark
                ? "text-zinc-400 hover:text-slate-900"
                : "text-zinc-500 hover:text-slate-900 hover:bg-slate-100"
            )}
          >
            <X className="w-4 h-4" />
          </button>
          {!isCustomSearch && (
            <SearchDropdown
              query={effectiveSearchQuery}
              onQueryChange={setEffectiveSearchQuery}
              onClose={() => {
                setShowSearch(false);
                setEffectiveSearchQuery("");
              }}
            />
          )}
        </div>
      )}
    </div>

    {/* Storage usage — mobile only (desktop has it in the sidebar) */}
    {user && user.storageLimit !== undefined && user.storageUsed !== undefined && (
      <div
        className={cn(
          "md:hidden border-b",
          isDark ? "border-white/[0.03]/30 bg-[#141414]/50" : "border-slate-200/50 bg-white/50"
        )}
      >
        <div className="flex items-center justify-between px-3 pt-1">
          <span className={cn("text-[10px] font-medium", isDark ? "text-zinc-500" : "text-zinc-400")}>
            Storage
          </span>
          <span className={cn("text-[10px]", isDark ? "text-zinc-400" : "text-zinc-500")}>
            {formatFileSize(Number(user.storageUsed))} / {formatFileSize(Number(user.storageLimit))}
          </span>
        </div>
        <div className={cn("h-[3px] mt-0.5", isDark ? "bg-[#1A1A1A]" : "bg-slate-200")}>
          <div
            className={cn(
              "h-full transition-all duration-300",
              Number(user.storageUsed) / Number(user.storageLimit) > 0.9
                ? "bg-red-500"
                : Number(user.storageUsed) / Number(user.storageLimit) > 0.7
                ? "bg-yellow-500"
                : "bg-blue-500"
            )}
            style={{
              width: `${Math.min((Number(user.storageUsed) / Number(user.storageLimit)) * 100, 100)}%`,
            }}
          />
        </div>
      </div>
    )}
    </div>
  );
}
