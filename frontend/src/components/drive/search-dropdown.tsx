
import { useState, useEffect, useRef } from "react";
import { useNavigate } from "react-router-dom";
import { Clock } from "lucide-react";
import { cn } from "@/lib/utils";
import { getJson } from "@/lib/api";
import { useTheme } from "@/components/providers/theme-provider";

import { KoraFolderIcon, KoraFileIcon } from "./kora-icon";

interface SearchResult {
  id: string;
  name: string;
  mimeType?: string;
  type: "file" | "folder";
  matchType?: "name" | "content";
  snippet?: string;
  matchStart?: number;
  location?: string;
}

interface SearchDropdownProps {
  query: string;
  onQueryChange: (q: string) => void;
  onClose: () => void;
}

export function SearchDropdown({ query, onQueryChange, onClose }: SearchDropdownProps) {
  const [results, setResults] = useState<SearchResult[]>([]);
  const [isLoading, setIsLoading] = useState(false);
  const [recentSearches, setRecentSearches] = useState<string[]>([]);
  const inputRef = useRef<HTMLInputElement>(null);
  const navigate = useNavigate();
  const { theme } = useTheme();
  const isDark = theme === "dark";

  useEffect(() => {
    inputRef.current?.focus();
    // Load recent searches from localStorage
    const saved = localStorage.getItem("recentSearches");
    if (saved) {
      setRecentSearches(JSON.parse(saved));
    }
  }, []);

  useEffect(() => {
    if (query.trim().length < 2) {
      setResults([]);
      return;
    }

    const debounce = setTimeout(async () => {
      setIsLoading(true);
      try {
        const data = await getJson<{ data: { folders: any[]; files: any[] } }>(`/api/search?q=${encodeURIComponent(query)}`);
        if (data) {
          const items: SearchResult[] = [
            ...data.data.folders.map((f: any) => ({ id: f.id, name: f.name, type: "folder" as const })),
            ...data.data.files.map((f: any) => ({
              id: f.id,
              name: f.name,
              mimeType: f.mimeType,
              type: "file" as const,
              matchType: f.matchType,
              snippet: f.snippet,
              matchStart: f.matchStart,
              location: f.location,
            })),
          ];
          setResults(items);
        }
      } catch {} finally {
        setIsLoading(false);
      }
    }, 300);

    return () => clearTimeout(debounce);
  }, [query]);

  // Close handling is delegated to the Header's click-outside listeners
  // (desktop + mobile containers). A listener here would break when both the
  // desktop pill and the hidden mobile overlay render the same dropdown, since
  // the hidden instance would treat any click in the visible one as "outside"
  // and close the search on mousedown — before the result's click fires.

  const saveToRecent = (q: string) => {
    const updated = [q, ...recentSearches.filter((s) => s !== q)].slice(0, 5);
    setRecentSearches(updated);
    localStorage.setItem("recentSearches", JSON.stringify(updated));
  };

  const handleSelect = (item: SearchResult) => {
    saveToRecent(query);
    if (item.type === "folder") {
      navigate(`/drive/folder/${item.id}`);
    } else {
      navigate(`/preview/${item.id}`);
    }
    onClose();
  };

  const handleRecentSelect = (q: string) => {
    onQueryChange(q);
  };

  const getFileIcon = (item: SearchResult) => {
    if (item.type === "folder") return <KoraFolderIcon className="w-5 h-5" />;
    return <KoraFileIcon name={item.name} mimeType={item.mimeType || ""} className="w-5 h-5" />;
  };

  const renderSnippet = (item: SearchResult) => {
    if (!item.snippet) return null;
    const start = item.matchStart ?? 0;
    const before = item.snippet.slice(0, start);
    const match = item.snippet.slice(start, start + query.trim().length) || item.snippet;
    const after = item.snippet.slice(start + query.trim().length);
    return (
      <span className={cn("block text-xs truncate", isDark ? "text-zinc-400" : "text-zinc-600")}>
        {before}
        <mark
          className={cn(
            "rounded-sm px-0.5",
            isDark ? "bg-amber-400/30 text-amber-200" : "bg-amber-200 text-amber-900"
          )}
        >
          {match}
        </mark>
        {after}
      </span>
    );
  };

  const showDropdown = query.trim().length >= 2 || recentSearches.length > 0;

  if (!showDropdown) return null;

  return (
    <div
      className={cn(
        "absolute top-full left-0 right-0 mt-1 border rounded-xl shadow-2xl overflow-hidden z-50",
        isDark ? "bg-[#1A1A1A] border-white/[0.04]" : "bg-white border-slate-200"
      )}
      onClick={(e) => e.stopPropagation()}
    >
      {/* Results */}
      <div className="max-h-80 overflow-y-auto">
        {query.trim().length < 2 ? (
          // Recent searches
          <div className="py-1">
            <div className="px-4 py-2 text-xs font-medium text-zinc-500 uppercase tracking-wider">
              Recent searches
            </div>
            {recentSearches.map((q, i) => (
              <button
                key={i}
                onClick={() => handleRecentSelect(q)}
                className={cn(
                  "w-full flex items-center gap-3 px-4 py-2 transition-colors text-left",
                  isDark ? "hover:bg-[#232323]" : "hover:bg-slate-100"
                )}
              >
                <Clock className="w-4 h-4 text-zinc-500" />
                <span className={cn("text-sm", isDark ? "text-zinc-300" : "text-zinc-700")}>{q}</span>
              </button>
            ))}
          </div>
        ) : isLoading ? (
          <div className="px-4 py-8 text-center">
            <div className="animate-spin rounded-full h-6 w-6 border-b-2 border-blue-500 mx-auto"></div>
          </div>
        ) : results.length === 0 ? (
          <div className="px-4 py-8 text-center text-zinc-500 text-sm">
            No results found
          </div>
        ) : (
          <div className="py-1">
            {results.map((item) => (
              <button
                key={item.id}
                onClick={() => handleSelect(item)}
                className={cn(
                  "w-full flex items-center gap-3 px-4 py-2.5 transition-colors text-left",
                  isDark ? "hover:bg-[#232323]" : "hover:bg-slate-100"
                )}
              >
                {getFileIcon(item)}
                <span className="min-w-0 flex-1">
                  <span
                    className={cn(
                      "block text-sm truncate",
                      isDark ? "text-white" : "text-slate-900"
                    )}
                  >
                    {item.name}
                  </span>
                  {item.location && item.type === "file" && (
                    <span className="block text-[11px] text-zinc-500 truncate">{item.location}</span>
                  )}
                  {renderSnippet(item)}
                </span>
                <span className="ml-auto text-xs text-zinc-500 capitalize shrink-0">
                  {item.matchType === "content" ? "in content" : item.type}
                </span>
              </button>
            ))}
          </div>
        )}
      </div>
    </div>
  );
}
