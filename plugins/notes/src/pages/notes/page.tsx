"use client";

import { useState, useEffect } from "react";
import { cn } from "@/lib/utils";
import { StickyNote, Plus, Search, Filter } from "lucide-react";

interface Note {
  id: string;
  title: string;
  content: string;
  isPinned: boolean;
  isFavorite: boolean;
  createdAt: string;
  updatedAt: string;
}

export default function NotesPage() {
  const [notes, setNotes] = useState<Note[]>([]);
  const [isLoading, setIsLoading] = useState(true);
  const [searchQuery, setSearchQuery] = useState("");

  useEffect(() => {
    fetchNotes();
  }, []);

  async function fetchNotes() {
    try {
      const res = await fetch("/api/notes");
      const data = await res.json();
      if (data.success) {
        setNotes(data.data);
      }
    } catch (error) {
      console.error("Failed to fetch notes:", error);
    } finally {
      setIsLoading(false);
    }
  }

  const filteredNotes = notes.filter(
    (note) =>
      note.title.toLowerCase().includes(searchQuery.toLowerCase()) ||
      note.content.toLowerCase().includes(searchQuery.toLowerCase())
  );

  return (
    <div className="h-full flex flex-col">
      {/* Header */}
      <div className="flex items-center justify-between p-4 border-b border-slate-200 dark:border-white/[0.04]">
        <div className="flex items-center gap-3">
          <StickyNote className="w-6 h-6 text-yellow-500" />
          <h1 className="text-xl font-semibold">Notes</h1>
        </div>
        <button className="flex items-center gap-2 px-4 py-2 bg-blue-600 text-white rounded-lg hover:bg-blue-700 transition-colors">
          <Plus className="w-4 h-4" />
          New Note
        </button>
      </div>

      {/* Search & Filter */}
      <div className="flex items-center gap-4 p-4 border-b border-slate-200 dark:border-white/[0.04]">
        <div className="flex-1 relative">
          <Search className="absolute left-3 top-1/2 -translate-y-1/2 w-4 h-4 text-zinc-400" />
          <input
            type="text"
            placeholder="Search notes..."
            value={searchQuery}
            onChange={(e) => setSearchQuery(e.target.value)}
            className="w-full pl-10 pr-4 py-2 bg-slate-100 dark:bg-[#1A1A1A] rounded-lg text-sm focus:outline-none focus:ring-2 focus:ring-blue-500"
          />
        </div>
        <button className="p-2 hover:bg-slate-100 dark:hover:bg-[#1A1A1A] rounded-lg transition-colors">
          <Filter className="w-4 h-4 text-zinc-400 dark:text-zinc-400" />
        </button>
      </div>

      {/* Notes List */}
      <div className="flex-1 overflow-auto p-4">
        {isLoading ? (
          <div className="grid grid-cols-1 md:grid-cols-2 lg:grid-cols-3 gap-4">
            {[1, 2, 3].map((i) => (
              <div
                key={i}
                className="h-40 bg-slate-100 dark:bg-[#1A1A1A] rounded-xl animate-pulse"
              />
            ))}
          </div>
        ) : filteredNotes.length === 0 ? (
          <div className="flex flex-col items-center justify-center h-full text-center">
            <StickyNote className="w-12 h-12 text-zinc-300 dark:text-zinc-400 mb-4" />
            <h3 className="text-lg font-medium text-white dark:text-white mb-2">
              No notes yet
            </h3>
            <p className="text-sm text-zinc-500 dark:text-zinc-400">
              Create your first note to get started
            </p>
          </div>
        ) : (
          <div className="grid grid-cols-1 md:grid-cols-2 lg:grid-cols-3 gap-4">
            {filteredNotes.map((note) => (
              <div
                key={note.id}
                className="p-4 bg-white dark:bg-[#141414] border border-slate-200 dark:border-white/[0.04] rounded-xl hover:shadow-lg transition-shadow cursor-pointer"
              >
                <h3 className="font-medium text-white dark:text-white mb-2 line-clamp-1">
                  {note.title}
                </h3>
                <p className="text-sm text-zinc-500 dark:text-zinc-400 line-clamp-3">
                  {note.content || "No content"}
                </p>
                <div className="mt-4 text-xs text-zinc-400 dark:text-zinc-500">
                  {new Date(note.updatedAt).toLocaleDateString()}
                </div>
              </div>
            ))}
          </div>
        )}
      </div>
    </div>
  );
}
