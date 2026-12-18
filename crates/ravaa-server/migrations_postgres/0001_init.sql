-- Ravaa-Drive PostgreSQL Schema
-- Adapted from SQLite migration 0001_init.sql (current as of migration)
-- Uses TEXT for IDs (CUID format, Prisma-compatible), TIMESTAMPTZ for timestamps, proper indexes

-- CreateTable: User
CREATE TABLE IF NOT EXISTS "User" (
    "id" TEXT NOT NULL PRIMARY KEY,
    "email" TEXT NOT NULL UNIQUE,
    "password" TEXT NOT NULL,
    "fullName" TEXT,
    "avatarPath" TEXT,
    "role" TEXT NOT NULL DEFAULT 'user',
    "storageLimit" BIGINT NOT NULL DEFAULT 5368709120,
    "storageUsed" BIGINT NOT NULL DEFAULT 0,
    "isActive" BOOLEAN NOT NULL DEFAULT true,
    "createdAt" TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    "updatedAt" TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

-- CreateTable: Group
CREATE TABLE IF NOT EXISTS "Group" (
    "id" TEXT NOT NULL PRIMARY KEY,
    "name" TEXT NOT NULL UNIQUE,
    "description" TEXT,
    "createdAt" TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    "updatedAt" TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

-- CreateTable: GroupMember
CREATE TABLE IF NOT EXISTS "GroupMember" (
    "id" TEXT NOT NULL PRIMARY KEY,
    "groupId" TEXT NOT NULL,
    "userId" TEXT NOT NULL,
    "role" TEXT NOT NULL DEFAULT 'member',
    "createdAt" TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    CONSTRAINT "GroupMember_groupId_fkey" FOREIGN KEY ("groupId") REFERENCES "Group" ("id") ON DELETE CASCADE ON UPDATE CASCADE,
    CONSTRAINT "GroupMember_userId_fkey" FOREIGN KEY ("userId") REFERENCES "User" ("id") ON DELETE CASCADE ON UPDATE CASCADE
);

-- CreateTable: Folder
CREATE TABLE IF NOT EXISTS "Folder" (
    "id" TEXT NOT NULL PRIMARY KEY,
    "name" TEXT NOT NULL,
    "parentId" TEXT,
    "ownerId" TEXT NOT NULL,
    "isTrashed" BOOLEAN NOT NULL DEFAULT false,
    "createdAt" TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    "updatedAt" TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    CONSTRAINT "Folder_parentId_fkey" FOREIGN KEY ("parentId") REFERENCES "Folder" ("id") ON DELETE SET NULL ON UPDATE CASCADE,
    CONSTRAINT "Folder_ownerId_fkey" FOREIGN KEY ("ownerId") REFERENCES "User" ("id") ON DELETE RESTRICT ON UPDATE CASCADE
);

-- CreateTable: File
CREATE TABLE IF NOT EXISTS "File" (
    "id" TEXT NOT NULL PRIMARY KEY,
    "name" TEXT NOT NULL,
    "folderId" TEXT,
    "ownerId" TEXT NOT NULL,
    "filePath" TEXT NOT NULL,
    "storageLocation" TEXT,
    "mimeType" TEXT NOT NULL,
    "fileSize" BIGINT NOT NULL,
    "isStarred" BOOLEAN NOT NULL DEFAULT false,
    "isTrashed" BOOLEAN NOT NULL DEFAULT false,
    "contentHash" TEXT,
    "createdAt" TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    "updatedAt" TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    CONSTRAINT "File_folderId_fkey" FOREIGN KEY ("folderId") REFERENCES "Folder" ("id") ON DELETE SET NULL ON UPDATE CASCADE,
    CONSTRAINT "File_ownerId_fkey" FOREIGN KEY ("ownerId") REFERENCES "User" ("id") ON DELETE RESTRICT ON UPDATE CASCADE
);

-- CreateTable: FileContentIndex
CREATE TABLE IF NOT EXISTS "FileContentIndex" (
    "id" TEXT NOT NULL PRIMARY KEY,
    "fileId" TEXT NOT NULL,
    "content" TEXT NOT NULL,
    "updatedAt" TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    CONSTRAINT "FileContentIndex_fileId_fkey" FOREIGN KEY ("fileId") REFERENCES "File" ("id") ON DELETE CASCADE ON UPDATE CASCADE
);

-- CreateTable: FileVersion
CREATE TABLE IF NOT EXISTS "FileVersion" (
    "id" TEXT NOT NULL PRIMARY KEY,
    "fileId" TEXT NOT NULL,
    "filePath" TEXT NOT NULL,
    "storageLocation" TEXT,
    "fileSize" BIGINT NOT NULL,
    "mimeType" TEXT NOT NULL,
    "createdAt" TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    CONSTRAINT "FileVersion_fileId_fkey" FOREIGN KEY ("fileId") REFERENCES "File" ("id") ON DELETE CASCADE ON UPDATE CASCADE
);

-- CreateTable: Share
CREATE TABLE IF NOT EXISTS "Share" (
    "id" TEXT NOT NULL PRIMARY KEY,
    "shareableType" TEXT NOT NULL,
    "shareableId" TEXT NOT NULL,
    "sharedById" TEXT NOT NULL,
    "sharedWithId" TEXT,
    "sharedWithGroupId" TEXT,
    "shareToken" TEXT,
    "visibility" TEXT NOT NULL DEFAULT 'PRIVATE',
    "permission" TEXT NOT NULL DEFAULT 'view',
    "passwordHash" TEXT,
    "maxViews" BIGINT,
    "viewCount" BIGINT NOT NULL DEFAULT 0,
    "allowDownload" BOOLEAN NOT NULL DEFAULT true,
    "revokedAt" TIMESTAMPTZ,
    "expiresAt" TIMESTAMPTZ,
    "recipientRemovedAt" TIMESTAMPTZ,
    "createdAt" TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    "updatedAt" TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

-- CreateTable: Notebook
CREATE TABLE IF NOT EXISTS "Notebook" (
    "id" TEXT NOT NULL PRIMARY KEY,
    "name" TEXT NOT NULL,
    "color" TEXT NOT NULL DEFAULT '#4F8EF7',
    "ownerId" TEXT NOT NULL,
    "parentId" TEXT,
    "position" BIGINT NOT NULL DEFAULT 0,
    "createdAt" TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    "updatedAt" TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    CONSTRAINT "Notebook_parentId_fkey" FOREIGN KEY ("parentId") REFERENCES "Notebook" ("id") ON DELETE SET NULL ON UPDATE CASCADE,
    CONSTRAINT "Notebook_ownerId_fkey" FOREIGN KEY ("ownerId") REFERENCES "User" ("id") ON DELETE CASCADE ON UPDATE CASCADE
);

-- CreateTable: Note
CREATE TABLE IF NOT EXISTS "Note" (
    "id" TEXT NOT NULL PRIMARY KEY,
    "title" TEXT NOT NULL,
    "content" TEXT NOT NULL DEFAULT '',
    "notebookId" TEXT,
    "ownerId" TEXT NOT NULL,
    "isPinned" BOOLEAN NOT NULL DEFAULT false,
    "isTrashed" BOOLEAN NOT NULL DEFAULT false,
    "isStarred" BOOLEAN NOT NULL DEFAULT false,
    "tags" TEXT,
    "createdAt" TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    "updatedAt" TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    CONSTRAINT "Note_notebookId_fkey" FOREIGN KEY ("notebookId") REFERENCES "Notebook" ("id") ON DELETE SET NULL ON UPDATE CASCADE,
    CONSTRAINT "Note_ownerId_fkey" FOREIGN KEY ("ownerId") REFERENCES "User" ("id") ON DELETE CASCADE ON UPDATE CASCADE
);

-- CreateTable: NoteVersion
CREATE TABLE IF NOT EXISTS "NoteVersion" (
    "id" TEXT NOT NULL PRIMARY KEY,
    "noteId" TEXT NOT NULL,
    "title" TEXT NOT NULL,
    "content" TEXT NOT NULL,
    "createdAt" TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    CONSTRAINT "NoteVersion_noteId_fkey" FOREIGN KEY ("noteId") REFERENCES "Note" ("id") ON DELETE CASCADE ON UPDATE CASCADE
);

-- CreateTable: Comment
CREATE TABLE IF NOT EXISTS "Comment" (
    "id" TEXT NOT NULL PRIMARY KEY,
    "noteId" TEXT NOT NULL,
    "userId" TEXT NOT NULL,
    "content" TEXT NOT NULL,
    "createdAt" TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    CONSTRAINT "Comment_noteId_fkey" FOREIGN KEY ("noteId") REFERENCES "Note" ("id") ON DELETE CASCADE ON UPDATE CASCADE,
    CONSTRAINT "Comment_userId_fkey" FOREIGN KEY ("userId") REFERENCES "User" ("id") ON DELETE CASCADE ON UPDATE CASCADE
);

-- CreateTable: Tag
CREATE TABLE IF NOT EXISTS "Tag" (
    "id" TEXT NOT NULL PRIMARY KEY,
    "name" TEXT NOT NULL,
    "color" TEXT NOT NULL DEFAULT '#4F8EF7',
    "ownerId" TEXT NOT NULL,
    "createdAt" TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    CONSTRAINT "Tag_ownerId_fkey" FOREIGN KEY ("ownerId") REFERENCES "User" ("id") ON DELETE CASCADE ON UPDATE CASCADE
);

-- CreateTable: TodoList
CREATE TABLE IF NOT EXISTS "TodoList" (
    "id" TEXT NOT NULL PRIMARY KEY,
    "name" TEXT NOT NULL,
    "color" TEXT NOT NULL DEFAULT '#4F8EF7',
    "ownerId" TEXT NOT NULL,
    "position" BIGINT NOT NULL DEFAULT 0,
    "createdAt" TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    "updatedAt" TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    CONSTRAINT "TodoList_ownerId_fkey" FOREIGN KEY ("ownerId") REFERENCES "User" ("id") ON DELETE CASCADE ON UPDATE CASCADE
);

-- CreateTable: Todo
CREATE TABLE IF NOT EXISTS "Todo" (
    "id" TEXT NOT NULL PRIMARY KEY,
    "title" TEXT NOT NULL,
    "description" TEXT,
    "isCompleted" BOOLEAN NOT NULL DEFAULT false,
    "priority" TEXT NOT NULL DEFAULT 'MEDIUM',
    "dueDate" TIMESTAMPTZ,
    "listId" TEXT,
    "ownerId" TEXT NOT NULL,
    "position" BIGINT NOT NULL DEFAULT 0,
    "createdAt" TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    "updatedAt" TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    CONSTRAINT "Todo_listId_fkey" FOREIGN KEY ("listId") REFERENCES "TodoList" ("id") ON DELETE SET NULL ON UPDATE CASCADE,
    CONSTRAINT "Todo_ownerId_fkey" FOREIGN KEY ("ownerId") REFERENCES "User" ("id") ON DELETE CASCADE ON UPDATE CASCADE
);

-- CreateTable: FileComment
CREATE TABLE IF NOT EXISTS "FileComment" (
    "id" TEXT NOT NULL PRIMARY KEY,
    "fileId" TEXT NOT NULL,
    "userId" TEXT NOT NULL,
    "content" TEXT NOT NULL,
    "createdAt" TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    CONSTRAINT "FileComment_fileId_fkey" FOREIGN KEY ("fileId") REFERENCES "File" ("id") ON DELETE CASCADE ON UPDATE CASCADE,
    CONSTRAINT "FileComment_userId_fkey" FOREIGN KEY ("userId") REFERENCES "User" ("id") ON DELETE CASCADE ON UPDATE CASCADE
);

-- CreateTable: FileTag
CREATE TABLE IF NOT EXISTS "FileTag" (
    "id" TEXT NOT NULL PRIMARY KEY,
    "fileId" TEXT NOT NULL,
    "userId" TEXT NOT NULL,
    "name" TEXT NOT NULL,
    "color" TEXT NOT NULL DEFAULT '#3b82f6',
    "createdAt" TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    CONSTRAINT "FileTag_fileId_fkey" FOREIGN KEY ("fileId") REFERENCES "File" ("id") ON DELETE CASCADE ON UPDATE CASCADE,
    CONSTRAINT "FileTag_userId_fkey" FOREIGN KEY ("userId") REFERENCES "User" ("id") ON DELETE CASCADE ON UPDATE CASCADE
);

-- CreateTable: UserPlugin
CREATE TABLE IF NOT EXISTS "UserPlugin" (
    "id" TEXT NOT NULL PRIMARY KEY,
    "userId" TEXT NOT NULL,
    "pluginId" TEXT NOT NULL,
    "enabled" BOOLEAN NOT NULL DEFAULT true,
    "createdAt" TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    "updatedAt" TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    CONSTRAINT "UserPlugin_userId_fkey" FOREIGN KEY ("userId") REFERENCES "User" ("id") ON DELETE CASCADE ON UPDATE CASCADE
);

-- CreateTable: Activity
CREATE TABLE IF NOT EXISTS "Activity" (
    "id" TEXT NOT NULL PRIMARY KEY,
    "userId" TEXT NOT NULL,
    "action" TEXT NOT NULL,
    "targetType" TEXT NOT NULL,
    "targetId" TEXT,
    "targetName" TEXT,
    "details" TEXT,
    "createdAt" TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    CONSTRAINT "Activity_userId_fkey" FOREIGN KEY ("userId") REFERENCES "User" ("id") ON DELETE CASCADE ON UPDATE CASCADE
);

-- CreateTable: ApiToken
CREATE TABLE IF NOT EXISTS "ApiToken" (
    "id" TEXT NOT NULL PRIMARY KEY,
    "userId" TEXT NOT NULL,
    "name" TEXT NOT NULL,
    "tokenHash" TEXT NOT NULL UNIQUE,
    "prefix" TEXT NOT NULL,
    "scopes" TEXT NOT NULL DEFAULT 'drive,notes,tasks,photos',
    "lastUsedAt" TIMESTAMPTZ,
    "expiresAt" TIMESTAMPTZ,
    "revokedAt" TIMESTAMPTZ,
    "createdAt" TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    CONSTRAINT "ApiToken_userId_fkey" FOREIGN KEY ("userId") REFERENCES "User" ("id") ON DELETE CASCADE ON UPDATE CASCADE
);

-- CreateTable: AppSettings
CREATE TABLE IF NOT EXISTS "AppSettings" (
    "id" TEXT NOT NULL PRIMARY KEY,
    "key" TEXT NOT NULL UNIQUE,
    "value" TEXT NOT NULL,
    "createdAt" TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    "updatedAt" TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

-- CreateTable: StorageLocation
CREATE TABLE IF NOT EXISTS "StorageLocation" (
    "id" TEXT NOT NULL PRIMARY KEY,
    "name" TEXT NOT NULL UNIQUE,
    "path" TEXT NOT NULL,
    "isDefault" BOOLEAN NOT NULL DEFAULT false,
    "createdAt" TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    "updatedAt" TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

-- Indexes
CREATE INDEX IF NOT EXISTS "User_email_idx" ON "User" ("email");
CREATE INDEX IF NOT EXISTS "User_role_idx" ON "User" ("role");
CREATE INDEX IF NOT EXISTS "Group_name_idx" ON "Group" ("name");
CREATE INDEX IF NOT EXISTS "GroupMember_groupId_idx" ON "GroupMember" ("groupId");
CREATE INDEX IF NOT EXISTS "GroupMember_userId_idx" ON "GroupMember" ("userId");
CREATE UNIQUE INDEX IF NOT EXISTS "GroupMember_groupId_userId_key" ON "GroupMember" ("groupId", "userId");
CREATE INDEX IF NOT EXISTS "Folder_ownerId_idx" ON "Folder" ("ownerId");
CREATE INDEX IF NOT EXISTS "Folder_parentId_idx" ON "Folder" ("parentId");
CREATE INDEX IF NOT EXISTS "Folder_ownerId_isTrashed_idx" ON "Folder" ("ownerId", "isTrashed");
CREATE INDEX IF NOT EXISTS "Folder_parentId_isTrashed_idx" ON "Folder" ("parentId", "isTrashed");
CREATE INDEX IF NOT EXISTS "File_ownerId_idx" ON "File" ("ownerId");
CREATE INDEX IF NOT EXISTS "File_folderId_idx" ON "File" ("folderId");
CREATE INDEX IF NOT EXISTS "File_isTrashed_idx" ON "File" ("isTrashed");
CREATE INDEX IF NOT EXISTS "File_isStarred_idx" ON "File" ("isStarred");
CREATE INDEX IF NOT EXISTS "File_contentHash_idx" ON "File" ("contentHash");
CREATE INDEX IF NOT EXISTS "File_storageLocation_idx" ON "File" ("storageLocation");
CREATE INDEX IF NOT EXISTS "File_folderId_isTrashed_ownerId_idx" ON "File" ("folderId", "isTrashed", "ownerId");
CREATE INDEX IF NOT EXISTS "File_ownerId_isStarred_idx" ON "File" ("ownerId", "isStarred");
CREATE INDEX IF NOT EXISTS "FileContentIndex_fileId_idx" ON "FileContentIndex" ("fileId");
CREATE UNIQUE INDEX IF NOT EXISTS "FileContentIndex_fileId_key" ON "FileContentIndex" ("fileId");
CREATE INDEX IF NOT EXISTS "FileVersion_fileId_idx" ON "FileVersion" ("fileId");
CREATE INDEX IF NOT EXISTS "FileVersion_fileId_createdAt_idx" ON "FileVersion" ("fileId", "createdAt");
CREATE INDEX IF NOT EXISTS "Share_shareableId_idx" ON "Share" ("shareableId");
CREATE INDEX IF NOT EXISTS "Share_shareToken_idx" ON "Share" ("shareToken");
CREATE UNIQUE INDEX IF NOT EXISTS "Share_shareToken_key" ON "Share" ("shareToken");
CREATE INDEX IF NOT EXISTS "Share_sharedById_idx" ON "Share" ("sharedById");
CREATE INDEX IF NOT EXISTS "Share_sharedWithId_idx" ON "Share" ("sharedWithId");
CREATE INDEX IF NOT EXISTS "Share_sharedWithGroupId_idx" ON "Share" ("sharedWithGroupId");
CREATE INDEX IF NOT EXISTS "Share_visibility_idx" ON "Share" ("visibility");
CREATE INDEX IF NOT EXISTS "Share_revokedAt_idx" ON "Share" ("revokedAt");
CREATE INDEX IF NOT EXISTS "Share_shareableType_shareableId_idx" ON "Share" ("shareableType", "shareableId");
CREATE UNIQUE INDEX IF NOT EXISTS "Share_shareableType_shareableId_sharedWithId_key" ON "Share" ("shareableType", "shareableId", "sharedWithId");
CREATE INDEX IF NOT EXISTS "Notebook_ownerId_idx" ON "Notebook" ("ownerId");
CREATE INDEX IF NOT EXISTS "Notebook_parentId_idx" ON "Notebook" ("parentId");
CREATE INDEX IF NOT EXISTS "Notebook_ownerId_position_idx" ON "Notebook" ("ownerId", "position");
CREATE INDEX IF NOT EXISTS "Note_notebookId_idx" ON "Note" ("notebookId");
CREATE INDEX IF NOT EXISTS "Note_ownerId_idx" ON "Note" ("ownerId");
CREATE INDEX IF NOT EXISTS "Note_ownerId_notebookId_idx" ON "Note" ("ownerId", "notebookId");
CREATE INDEX IF NOT EXISTS "Note_ownerId_isPinned_idx" ON "Note" ("ownerId", "isPinned");
CREATE INDEX IF NOT EXISTS "Note_ownerId_isTrashed_idx" ON "Note" ("ownerId", "isTrashed");
CREATE INDEX IF NOT EXISTS "Note_ownerId_isStarred_idx" ON "Note" ("ownerId", "isStarred");
CREATE INDEX IF NOT EXISTS "NoteVersion_noteId_idx" ON "NoteVersion" ("noteId");
CREATE INDEX IF NOT EXISTS "NoteVersion_noteId_createdAt_idx" ON "NoteVersion" ("noteId", "createdAt");
CREATE INDEX IF NOT EXISTS "Comment_noteId_idx" ON "Comment" ("noteId");
CREATE INDEX IF NOT EXISTS "Comment_noteId_createdAt_idx" ON "Comment" ("noteId", "createdAt");
CREATE INDEX IF NOT EXISTS "Tag_ownerId_idx" ON "Tag" ("ownerId");
CREATE INDEX IF NOT EXISTS "Tag_name_idx" ON "Tag" ("name");
CREATE UNIQUE INDEX IF NOT EXISTS "Tag_ownerId_name_key" ON "Tag" ("ownerId", "name");
CREATE INDEX IF NOT EXISTS "TodoList_ownerId_idx" ON "TodoList" ("ownerId");
CREATE INDEX IF NOT EXISTS "TodoList_ownerId_position_idx" ON "TodoList" ("ownerId", "position");
CREATE INDEX IF NOT EXISTS "Todo_listId_idx" ON "Todo" ("listId");
CREATE INDEX IF NOT EXISTS "Todo_ownerId_idx" ON "Todo" ("ownerId");
CREATE INDEX IF NOT EXISTS "Todo_ownerId_isCompleted_idx" ON "Todo" ("ownerId", "isCompleted");
CREATE INDEX IF NOT EXISTS "Todo_ownerId_dueDate_idx" ON "Todo" ("ownerId", "dueDate");
CREATE INDEX IF NOT EXISTS "FileComment_fileId_idx" ON "FileComment" ("fileId");
CREATE INDEX IF NOT EXISTS "FileComment_fileId_createdAt_idx" ON "FileComment" ("fileId", "createdAt");
CREATE INDEX IF NOT EXISTS "FileComment_userId_idx" ON "FileComment" ("userId");
CREATE INDEX IF NOT EXISTS "FileTag_fileId_idx" ON "FileTag" ("fileId");
CREATE INDEX IF NOT EXISTS "FileTag_userId_idx" ON "FileTag" ("userId");
CREATE UNIQUE INDEX IF NOT EXISTS "FileTag_fileId_name_key" ON "FileTag" ("fileId", "name");
CREATE INDEX IF NOT EXISTS "UserPlugin_userId_idx" ON "UserPlugin" ("userId");
CREATE UNIQUE INDEX IF NOT EXISTS "UserPlugin_userId_pluginId_key" ON "UserPlugin" ("userId", "pluginId");
CREATE INDEX IF NOT EXISTS "Activity_userId_idx" ON "Activity" ("userId");
CREATE INDEX IF NOT EXISTS "Activity_userId_createdAt_idx" ON "Activity" ("userId", "createdAt");
CREATE INDEX IF NOT EXISTS "Activity_targetType_targetId_idx" ON "Activity" ("targetType", "targetId");
CREATE INDEX IF NOT EXISTS "Activity_createdAt_idx" ON "Activity" ("createdAt");
CREATE INDEX IF NOT EXISTS "ApiToken_tokenHash_idx" ON "ApiToken" ("tokenHash");
CREATE UNIQUE INDEX IF NOT EXISTS "ApiToken_tokenHash_key" ON "ApiToken" ("tokenHash");
CREATE INDEX IF NOT EXISTS "ApiToken_userId_idx" ON "ApiToken" ("userId");
CREATE INDEX IF NOT EXISTS "AppSettings_key_idx" ON "AppSettings" ("key");
CREATE UNIQUE INDEX IF NOT EXISTS "AppSettings_key_key" ON "AppSettings" ("key");
CREATE INDEX IF NOT EXISTS "StorageLocation_isDefault_idx" ON "StorageLocation" ("isDefault");