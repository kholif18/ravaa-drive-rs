import { useState } from "react";
import { FileText, FileSpreadsheet, Presentation, Loader2 } from "lucide-react";
import { cn } from "@/lib/utils";
import { useTheme } from "@/components/providers/theme-provider";
import { OFFICE_TEMPLATES, type OfficeTemplateKind } from "@/lib/office-templates";
import { Modal, ModalHeader, ModalBody, ModalFooter } from "@/components/ui/modal";

interface CreateOfficeFileModalProps {
  folderId: string | null;
  /** Which office document kind to create (Word/Spreadsheet/Presentation). */
  kind: OfficeTemplateKind;
  /** Public share token — signs the request so anonymous link editors can create office files. */
  token?: string | null;
  onClose: () => void;
  /** Called with the created file record (id) so the caller can open the editor. */
  onCreated: (file: { id: string }) => void;
}

const KIND_META: Record<
  OfficeTemplateKind,
  { title: string; icon: typeof FileText; accent: string }
> = {
  word: {
    title: "New Word Document",
    icon: FileText,
    accent: "bg-blue-500/20 text-blue-400",
  },
  spreadsheet: {
    title: "New Spreadsheet",
    icon: FileSpreadsheet,
    accent: "bg-green-500/20 text-green-400",
  },
  presentation: {
    title: "New Presentation",
    icon: Presentation,
    accent: "bg-orange-500/20 text-orange-400",
  },
};

/**
 * "New Word / New Spreadsheet / New Presentation" — same pattern as
 * CreateTextFileModal. Creates a file seeded with a minimal OOXML
 * template so the Collabora editor opens instantly.
 */
export function CreateOfficeFileModal({
  folderId,
  kind,
  token,
  onClose,
  onCreated,
}: CreateOfficeFileModalProps) {
  const info = OFFICE_TEMPLATES[kind];
  const meta = KIND_META[kind];
  const Icon = meta.icon;
  const [name, setName] = useState(info.defaultName);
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
        body: JSON.stringify({ name: name.trim(), folderId, template: kind }),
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
        title={meta.title}
        onClose={onClose}
        icon={
          <div className={cn("p-1.5 rounded-lg", meta.accent)}>
            <Icon className="w-4 h-4" />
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
            htmlFor="officeFileName"
            className={cn(
              "block text-xs font-medium mb-1.5",
              isDark ? "text-zinc-300" : "text-zinc-700"
            )}
          >
            File name
          </label>
          <input
            id="officeFileName"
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
            placeholder={info.defaultName}
          />
          <p className="text-[11px] text-zinc-500 mt-1.5">
            A {info.extension.toUpperCase()} file will be created in this folder — the editor
            opens right away.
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