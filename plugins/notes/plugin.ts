// @ts-nocheck
/**
 * Notes & Tasks Plugin
 * 
 * Ravaa-style notes with task management.
 * Features:
 * - Notebooks (nested folders for notes)
 * - Markdown notes with rich preview
 * - Tags for organization
 * - Task management with priorities and due dates
 * - Embed support for sharing
 */

import type { PluginContext } from "@/lib/plugins/types";

/**
 * Register phase: runs once when plugin is loaded
 */
export function register(ctx: PluginContext) {
  ctx.logger.info("Registering Notes & Tasks plugin");

  // Register navigation
  ctx.navigation.add({
    label: "Notes",
    href: "/drive/notes",
    icon: "StickyNote",
    section: "tools",
    order: 20,
  });

  // Register share type for notes
  ctx.share.register("note", {
    getModel: async () => {
      // Return Note model for sharing
      // In production, this would be the actual Prisma model
      return { name: "Note" };
    },
    getShareUrl: (id: string) => `/shared/note/${id}`,
    getAccessUrl: (token: string) => `/shared/${token}`,
  });

  // Register event listeners
  ctx.events.on("user:created", async (data: { userId: string }) => {
    ctx.logger.info(`User created: ${data.userId}`);
    // Could initialize default notebooks here
  });

  ctx.logger.info("Notes & Tasks plugin registered");
}

/**
 * Boot phase: runs after all plugins are registered
 */
export function boot(ctx: PluginContext) {
  ctx.logger.info("Booting Notes & Tasks plugin");

  // Schedule cleanup job (runs daily at 2 AM)
  ctx.scheduler.schedule(
    "note-cleanup",
    "0 2 * * *",
    async () => {
      ctx.logger.info("Running note cleanup job");
      // Clean up orphaned attachments, archive old notes, etc.
    }
  );

  ctx.logger.info("Notes & Tasks plugin booted");
}

/**
 * Uninstall phase: cleanup when plugin is disabled
 */
export async function uninstall(ctx: PluginContext) {
  ctx.logger.info("Uninstalling Notes & Tasks plugin");
  // Note: data is preserved, only plugin is unloaded
  // Users can re-enable without data loss
}
