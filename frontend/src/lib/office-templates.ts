/**
 * Metadata template Office untuk dialog "New Word / Spreadsheet / Presentation".
 *
 * CATATAN PORT: versi repo lama juga membawa field `content` (paket OOXML
 * base64) yang di-seed ke file saat create. Pada migrasi Rust, template
 * OOXML hidup di server (`ravaa-server/src/files/office_templates.rs`) dan
 * rute `POST /api/files/create` mengisinya sendiri dari parameter
 * `template` — frontend cukup mengirim jenisnya. Field `content` karena
 * itu tidak lagi diekspor di sini.
 */

export type OfficeTemplateKind = "word" | "spreadsheet" | "presentation";

export interface OfficeTemplateInfo {
  /** Default file name shown in the creation dialog (without folder part). */
  defaultName: string;
  extension: string;
  mimeType: string;
}

export const OFFICE_TEMPLATES: Record<OfficeTemplateKind, OfficeTemplateInfo> = {
  word: {
    defaultName: "Untitled.docx",
    extension: "docx",
    mimeType:
      "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
  },
  spreadsheet: {
    defaultName: "Untitled.xlsx",
    extension: "xlsx",
    mimeType:
      "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
  },
  presentation: {
    defaultName: "Untitled.pptx",
    extension: "pptx",
    mimeType:
      "application/vnd.openxmlformats-officedocument.presentationml.presentation",
  },
};
