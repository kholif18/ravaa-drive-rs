import { useState } from "react";
import { FileText, Loader2 } from "lucide-react";
import { cn } from "@/lib/utils";
import { useTheme } from "@/components/providers/theme-provider";
import { Modal, ModalHeader, ModalBody, ModalFooter } from "@/components/ui/modal";

interface CreateTextFileModalProps {
  folderId: string | null;
  /** Public share token — signs the request so anonymous link editors can create text files. */
  token?: string | null;
  onClose: () => void;
  /** Called with the created file record (id) so the caller can open the editor. */
  onCreated: (file: { id: string }) => void;
}

/**
 * Styled replacement for the browser's native `prompt()` used by
 * "New Text File" — same pattern as CreateFolderModal.
 */
export function CreateTextFileModal({
  folderId,
  token,
  onClose,
  onCreated,
}: CreateTextFileModalProps) {
  const [name, setName] = useState("Untitled.txt");
  const [isLoading, setIsLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const { theme } = useTheme();
  const isDark = theme === "dark";

  const handleSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    setIsLoading(true);
    setError(null);

    try {
      const url = `/api/files/create${token ? `?token=${encodeURIComponent(token)}` : ""}`;
      const response = await fetch(url, {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ name: name.trim(), folderId }),
      });

      const data = await response.json();

      if (!data.success) {
        setError(data.error || "Failed to create file");
        return;
      }

      onCreated(data.data.file);
    } catch {
      setError("An error occurred. Please try again.");
    } finally {
      setIsLoading(false);
    }
  };

  return (
    <Modal onClose={onClose} size="sm">
      <ModalHeader
        title="New Text File"
        onClose={onClose}
        icon={
          <div className="p-1.5 bg-blue-500/20 rounded-lg">
            <FileText className="w-4 h-4 text-blue-400" />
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
            htmlFor="textFileName"
            className={cn(
              "block text-xs font-medium mb-1.5",
              isDark ? "text-zinc-300" : "text-zinc-700"
            )}
          >
            File name
          </label>
          <input
            id="textFileName"
            type="text"
            value={name}
            onChange={(e) => setName(e.target.value)}
            required
            autoFocus
            onFocus={(e) => {
              // Select the base name so typing replaces it ("Untitled" part).
              const dot = e.target.value.lastIndexOf(".");
              e.target.setSelectionRange(0, dot > 0 ? dot : e.target.value.length);
            }}
            className={cn(
              "w-full px-3 py-2 border rounded-lg text-sm focus:outline-none focus:ring-1 focus:ring-blue-500",
              isDark
                ? "bg-[#141414] border-white/[0.04] text-white placeholder-zinc-500"
                : "bg-white border-slate-300 text-slate-900 placeholder-zinc-400"
            )}
            placeholder="Untitled.txt"
          />
          <p className="text-[11px] text-zinc-500 mt-1.5">
            A text file will be created in this folder — you can edit it right away.
          </p>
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