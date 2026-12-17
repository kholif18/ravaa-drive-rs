// @ts-nocheck
import { NextRequest, NextResponse } from "next/server";
import { prisma } from "@/lib/prisma";
import { getServerAuth } from "@/lib/auth";

/**
 * GET /api/notes
 * 
 * Get all notes for the current user.
 */
export async function GET(request: NextRequest) {
  try {
    const user = await getServerAuth();
    if (!user) {
      return NextResponse.json(
        { success: false, error: "Unauthorized" },
        { status: 401 }
      );
    }

    const { searchParams } = new URL(request.url);
    const notebookId = searchParams.get("notebookId");
    const isArchived = searchParams.get("isArchived") === "true";
    const isTask = searchParams.get("isTask") === "true";

    const notes = await prisma.note.findMany({
      where: {
        userId: user.id,
        ...(notebookId && { notebookId }),
        ...(isArchived !== undefined && { isArchived }),
        ...(isTask !== undefined && { isTask }),
      },
      include: {
        notebook: true,
      },
      orderBy: [
        { isPinned: "desc" },
        { updatedAt: "desc" },
      ],
    });

    return NextResponse.json({
      success: true,
      data: notes,
    });
  } catch (error) {
    console.error("Failed to fetch notes:", error);
    return NextResponse.json(
      { success: false, error: "Failed to fetch notes" },
      { status: 500 }
    );
  }
}

/**
 * POST /api/notes
 * 
 * Create a new note.
 */
export async function POST(request: NextRequest) {
  try {
    const user = await getServerAuth();
    if (!user) {
      return NextResponse.json(
        { success: false, error: "Unauthorized" },
        { status: 401 }
      );
    }

    const body = await request.json();
    const { title, content, notebookId, isTask, priority, dueDate } = body;

    if (!title) {
      return NextResponse.json(
        { success: false, error: "Title is required" },
        { status: 400 }
      );
    }

    const note = await prisma.note.create({
      data: {
        title,
        content: content || "",
        notebookId,
        userId: user.id,
      },
      include: {
        notebook: true,
      },
    });

    return NextResponse.json({
      success: true,
      data: note,
    });
  } catch (error) {
    console.error("Failed to create note:", error);
    return NextResponse.json(
      { success: false, error: "Failed to create note" },
      { status: 500 }
    );
  }
}
