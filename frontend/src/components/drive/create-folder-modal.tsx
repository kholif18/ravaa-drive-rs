import { useState } from "react";
import { Loader2 } from "lucide-react";
import { KoraFolderIcon } from "./kora-icon";
import { cn } from "@/lib/utils";
import { useTheme } from "@/components/providers/theme-provider";
import { Modal, ModalHeader, ModalBody, ModalFooter } from "@/components/ui/modal";

interface CreateFolderModalProps {
  folderId: string | null;
  /** Public share token — signs the request so anonymous link editors can create folders. */
  token?: string | null;
  onClose: () => void;
  onComplete: () => void;
}

export function CreateFolderModal({
  folderId,
  token,
  onClose,
  onComplete,
}: CreateFolderModalProps) {
  const [name, setName] = useState("");
  const [isLoading, setIsLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const { theme } = useTheme();
  const isDark = theme === "dark";

  const handleSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    setIsLoading(true);
    setError(null);

    try {
      const url = `/api/folders${token ? `?token=${encodeURIComponent(token)}` : ""}`;
      const response = await fetch(url, {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ name: name.trim(), parentId: folderId }),
      });

      const data = await response.json();

      if (!data.success) {
        setError(data.error || "Failed to create folder");
        return;
      }

      onComplete();
    } catch {
      setError("An error occurred. Please try again.");
    } finally {
      setIsLoading(false);
    }
  };

  return (
    <Modal onClose={onClose} size="sm">
      <ModalHeader
        title="New Folder"
        onClose={onClose}
        icon={
          <div className="p-1.5 bg-yellow-500/20 rounded-lg">
            <KoraFolderIcon className="w-5 h-5" />
          </div>
        }
      />

      <form onSubmit={handleSubmit}>
        <ModalBody className="px-4 py-3">
          {error && (
            <div
              className={cn(
                "mb-3 p-2 border rounded-lg text-xs",
                isDark
                  ? "bg-red-500/20 border-red-500/50 text-red-200"
                  : "bg-red-50 border-red-200 text-red-600"
              )}
            >
              {error}
            </div>
          )}

          <label
            htmlFor="folderName"
            className={cn(
              "block text-xs font-medium mb-1.5",
              isDark ? "text-zinc-300" : "text-zinc-700"
            )}
          >
            Folder name
          </label>
          <input
            id="folderName"
            type="text"
            value={name}
            onChange={(e) => setName(e.target.value)}
            required
            autoFocus
            className={cn(
              "w-full px-3 py-2 border rounded-lg text-sm focus:outline-none focus:ring-1 focus:ring-blue-500",
              isDark
                ? "bg-[#141414] border-white/[0.04] text-white placeholder-zinc-500"
                : "bg-white border-slate-300 text-slate-900 placeholder-zinc-400"
            )}
            placeholder="My Folder"
          />
        </ModalBody>

        <ModalFooter>
          <button
            type="button"
            onClick={onClose}
            className={cn(
              "px-3 py-1.5 text-xs rounded-lg transition-colors",
              isDark
                ? "text-zinc-300 hover:text-white hover:bg-[#232323]"
                : "text-zinc-600 hover:text-slate-900 hover:bg-slate-100"
            )}
          >
            Cancel
          </button>
          <button
            type="submit"
            disabled={isLoading || !name.trim()}
            className={cn(
              "px-3 py-1.5 text-xs bg-blue-600 hover:bg-blue-700 text-white rounded-lg transition-colors flex items-center gap-1.5",
              (isLoading || !name.trim()) && "opacity-50 cursor-not-allowed"
            )}
          >
            {isLoading ? (
              <>
                <Loader2 className="w-3 h-3 animate-spin" />
                Creating...
              </>
            ) : (
              "Create"
            )}
          </button>
        </ModalFooter>
      </form>
    </Modal>
  );
}
