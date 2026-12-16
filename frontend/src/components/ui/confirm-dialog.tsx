"use client";
import { useState, useEffect } from "react";
import { AlertTriangle, Trash2, Loader2 } from "lucide-react";
import { Modal, ModalHeader, ModalBody, ModalFooter } from "@/components/ui/modal";
import { cn } from "@/lib/utils";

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
            {variant === "danger" ? <Trash2 className="w-4 h-4 text-red-400" /> : <AlertTriangle className="w-4 h-4 text-blue-400" />}
          </div>
        }
      />
      <ModalBody className="px-4 py-3">
        {description && <p className="text-xs text-zinc-400">{description}</p>}
      </ModalBody>
      <ModalFooter>
        <button
          type="button"
          onClick={onCancel}
          disabled={loading}
          className="px-3 py-1.5 text-xs text-zinc-300 hover:text-white hover:bg-[#232323] rounded-lg transition-colors disabled:opacity-50"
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
            className="w-full px-3 py-2 bg-[#141414] border border-white/[0.04] rounded-lg text-sm text-white placeholder-zinc-500 focus:outline-none focus:ring-1 focus:ring-blue-500"
          />
        </ModalBody>
        <ModalFooter>
          <button
            type="button"
            onClick={onCancel}
            className="px-3 py-1.5 text-xs text-zinc-300 hover:text-white hover:bg-[#232323] rounded-lg transition-colors"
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
