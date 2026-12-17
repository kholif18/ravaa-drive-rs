"use client";
import { useState, useEffect } from "react";
import { AlertTriangle, Trash2, Loader2 } from "lucide-react";
import { Modal, ModalHeader, ModalBody, ModalFooter } from "@/components/ui/modal";
import { cn } from "@/lib/utils";
import { useTheme } from "@/components/providers/theme-provider";

interface ConfirmDialogProps {
  open: boolean;
  title: string;
  description?: string;
  confirmText?: string;
  cancelText?: string;
  confirmLabel?: string;
  cancelLabel?: string;
  variant?: "danger" | "default";
  loading?: boolean;
  onConfirm: () => void;
  onCancel: () => void;
}

export function ConfirmDialog({
  open,
  title,
  description,
  confirmText,
  cancelText,
  confirmLabel,
  cancelLabel,
  variant = "danger",
  loading = false,
  onConfirm,
  onCancel,
}: ConfirmDialogProps) {
  const { theme } = useTheme();
  const isDark = theme === "dark";
  const finalConfirm = confirmText ?? confirmLabel ?? "Hapus";
  const finalCancel = cancelText ?? cancelLabel ?? "Batal";
  if (!open) return null;
  return (
    <Modal onClose={onCancel} size="sm">
      <ModalHeader
        title={title}
        onClose={onCancel}
        icon={
          <div className={cn("p-1.5 rounded-lg", variant === "danger" ? "bg-red-500/20" : "bg-blue-500/20")}>
            {variant === "danger" ? (
              <Trash2 className={cn("w-4 h-4", isDark ? "text-red-400" : "text-red-500")} />
            ) : (
              <AlertTriangle className={cn("w-4 h-4", isDark ? "text-blue-400" : "text-blue-500")} />
            )}
          </div>
        }
      />
      <ModalBody className="px-4 py-3">
        {description && (
          <p className={cn("text-xs", isDark ? "text-zinc-400" : "text-zinc-600")}>
            {description}
          </p>
        )}
      </ModalBody>
      <ModalFooter>
        <button
          type="button"
          onClick={onCancel}
          disabled={loading}
          className={cn(
            "px-3 py-1.5 text-xs rounded-lg transition-colors disabled:opacity-50",
            isDark
              ? "text-zinc-300 hover:text-white hover:bg-[#232323]"
              : "text-zinc-600 hover:text-slate-900 hover:bg-slate-100"
          )}
        >
          {finalCancel}
        </button>
        <button
          type="button"
          onClick={onConfirm}
          disabled={loading}
          className={cn(
            "px-3 py-1.5 text-xs rounded-lg transition-colors flex items-center gap-1.5 disabled:opacity-50",
            variant === "danger" ? "bg-red-600 hover:bg-red-700 text-white" : "bg-blue-600 hover:bg-blue-700 text-white"
          )}
        >
          {loading && <Loader2 className="w-3 h-3 animate-spin" />}
          {finalConfirm}
        </button>
      </ModalFooter>
    </Modal>
  );
}

interface PromptDialogProps {
  open: boolean;
  title: string;
  placeholder?: string;
  defaultValue?: string;
  confirmText?: string;
  cancelText?: string;
  onSubmit: (value: string) => void;
  onCancel: () => void;
}

export function PromptDialog({ open, title, placeholder, defaultValue = "", confirmText = "Buat", cancelText = "Batal", onSubmit, onCancel }: PromptDialogProps) {
  const [value, setValue] = useState("");
  const { theme } = useTheme();
  const isDark = theme === "dark";
  useEffect(() => { if (open) setValue(defaultValue); }, [open, defaultValue]);
  if (!open) return null;
  const handleSubmit = (e: React.FormEvent) => {
    e.preventDefault();
    if (value.trim()) onSubmit(value.trim());
  };
  return (
    <Modal onClose={onCancel} size="sm">
      <ModalHeader title={title} onClose={onCancel} />
      <form onSubmit={handleSubmit}>
        <ModalBody className="px-4 py-3">
          <input
            autoFocus
            value={value}
            onChange={(e) => setValue(e.target.value)}
            placeholder={placeholder}
            className={cn(
              "w-full px-3 py-2 border rounded-lg text-sm focus:outline-none focus:ring-1 focus:ring-blue-500",
              isDark
                ? "bg-[#141414] border-white/[0.04] text-white placeholder-zinc-500"
                : "bg-white border-slate-300 text-slate-900 placeholder-zinc-400"
            )}
          />
        </ModalBody>
        <ModalFooter>
          <button
            type="button"
            onClick={onCancel}
            className={cn(
              "px-3 py-1.5 text-xs rounded-lg transition-colors",
              isDark
                ? "text-zinc-300 hover:text-white hover:bg-[#232323]"
                : "text-zinc-600 hover:text-slate-900 hover:bg-slate-100"
            )}
          >
            {cancelText}
          </button>
          <button
            type="submit"
            disabled={!value.trim()}
            className="px-3 py-1.5 text-xs bg-blue-600 hover:bg-blue-700 text-white rounded-lg transition-colors disabled:opacity-50"
          >
            {confirmText}
          </button>
        </ModalFooter>
      </form>
    </Modal>
  );
}
