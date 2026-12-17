"use client";

import { useState, useEffect } from "react";
import { cn } from "@/lib/utils";
import { StickyNote, ExternalLink } from "lucide-react";

interface Note {
  id: string;
  title: string;
  content: string;
  createdAt: string;
}

interface EmbedPageProps {
  searchParams: {
    id?: string;
    token?: string;
  };
}

export default function EmbedPage({ searchParams }: EmbedPageProps) {
  const [note, setNote] = useState<Note | null>(null);
  const [isLoading, setIsLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    if (searchParams.id) {
      fetchNoteById(searchParams.id);
    } else if (searchParams.token) {
      fetchNoteByToken(searchParams.token);
    }
  }, [searchParams.id, searchParams.token]);

  async function fetchNoteById(id: string) {
    try {
      const res = await fetch(`/api/notes/${id}`);
      const data = await res.json();
      if (data.success) {
        setNote(data.data);
      } else {
        setError("Note not found");
      }
    } catch (err) {
      setError("Failed to load note");
    } finally {
      setIsLoading(false);
    }
  }

  async function fetchNoteByToken(token: string) {
    try {
      const res = await fetch(`/api/shared/${token}`);
      const data = await res.json();
      if (data.success) {
        setNote(data.data);
      } else {
        setError("Note not found or not shared");
      }
    } catch (err) {
      setError("Failed to load note");
    } finally {
      setIsLoading(false);
    }
  }

  if (isLoading) {
    return (
      <div className="flex items-center justify-center h-screen">
        <div className="animate-spin rounded-full h-8 w-8 border-b-2 border-blue-600" />
      </div>
    );
  }

  if (error || !note) {
    return (
      <div className="flex flex-col items-center justify-center h-screen text-center">
        <StickyNote className="w-12 h-12 text-zinc-300 mb-4" />
        <h3 className="text-lg font-medium text-white mb-2">
          {error || "Note not found"}
        </h3>
      </div>
    );
  }

  return (
    <div className="min-h-screen bg-white dark:bg-[#141414]">
      <div className="max-w-4xl mx-auto p-6">
        {/* Header */}
        <div className="flex items-center justify-between mb-6">
          <h1 className="text-2xl font-bold text-white dark:text-white">
            {note.title}
          </h1>
          <a
            href={`/drive/notes/${note.id}`}
            target="_blank"
            rel="noopener noreferrer"
            className="flex items-center gap-2 text-sm text-blue-600 hover:text-blue-700"
          >
            Open in Ravaa Drive
            <ExternalLink className="w-4 h-4" />
          </a>
        </div>

        {/* Content */}
        <div className="prose prose-slate dark:prose-invert max-w-none">
          <div className="whitespace-pre-wrap text-zinc-300 dark:text-zinc-300">
            {note.content || "No content"}
          </div>
        </div>

        {/* Footer */}
        <div className="mt-8 pt-4 border-t border-slate-200 dark:border-white/[0.04]">
          <p className="text-sm text-zinc-500 dark:text-zinc-400">
            Created: {new Date(note.createdAt).toLocaleDateString()}
          </p>
        </div>
      </div>
    </div>
  );
}
