import type { SortOption } from "@/components/layout/header";

interface SortableItem {
  name: string;
  createdAt: string;
  fileSize?: bigint;
  isStarred?: boolean;
  mimeType?: string;
}

// MIME type categories for type-based sorting (like Windows Explorer)
const MIME_CATEGORIES: Record<string, number> = {
  // Folders (handled separately)
  
  // Images
  "image/jpeg": 1,
  "image/png": 1,
  "image/gif": 1,
  "image/webp": 1,
  "image/svg+xml": 1,
  "image/bmp": 1,
  "image/tiff": 1,
  
  // Documents
  "application/pdf": 2,
  "application/msword": 2,
  "application/vnd.openxmlformats-officedocument.wordprocessingml.document": 2,
  "application/vnd.ms-excel": 2,
  "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet": 2,
  "application/vnd.ms-powerpoint": 2,
  "application/vnd.openxmlformats-officedocument.presentationml.presentation": 2,
  "text/plain": 2,
  "text/csv": 2,
  "text/markdown": 2,
  
  // Videos
  "video/mp4": 3,
  "video/webm": 3,
  "video/quicktime": 3,
  "video/x-msvideo": 3,
  "video/x-matroska": 3,
  
  // Audio
  "audio/mpeg": 4,
  "audio/wav": 4,
  "audio/ogg": 4,
  "audio/flac": 4,
  "audio/aac": 4,
  "audio/mp4": 4,
  
  // Archives
  "application/zip": 5,
  "application/x-rar-compressed": 5,
  "application/x-7z-compressed": 5,
  "application/gzip": 5,
  "application/x-tar": 5,
};

function getMimeCategory(mimeType?: string): number {
  if (!mimeType) return 99; // Unknown = last
  return MIME_CATEGORIES[mimeType] || 99;
}

export function sortItems<T extends SortableItem>(
  items: T[],
  sortBy: SortOption,
  foldersFirst: boolean = true
): T[] {
  const sorted = [...items].sort((a, b) => {
    // If foldersFirst, starred items come first
    if (foldersFirst && a.isStarred !== undefined && b.isStarred !== undefined) {
      if (a.isStarred && !b.isStarred) return -1;
      if (!a.isStarred && b.isStarred) return 1;
    }

    switch (sortBy) {
      case "name-asc":
        return a.name.localeCompare(b.name);
      case "name-desc":
        return b.name.localeCompare(a.name);
      case "date-newest":
        return new Date(b.createdAt).getTime() - new Date(a.createdAt).getTime();
      case "date-oldest":
        return new Date(a.createdAt).getTime() - new Date(b.createdAt).getTime();
      case "size-largest":
        if (a.fileSize !== undefined && b.fileSize !== undefined) {
          return Number(b.fileSize) - Number(a.fileSize);
        }
        return 0;
      case "size-smallest":
        if (a.fileSize !== undefined && b.fileSize !== undefined) {
          return Number(a.fileSize) - Number(b.fileSize);
        }
        return 0;
      case "type":
        const catA = getMimeCategory(a.mimeType);
        const catB = getMimeCategory(b.mimeType);
        if (catA !== catB) return catA - catB;
        return a.name.localeCompare(b.name);
      default:
        return 0;
    }
  });

  return sorted;
}
