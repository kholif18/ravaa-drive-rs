-- Calendar local: PostgreSQL
CREATE TABLE IF NOT EXISTS "Calendar" (
    "id" TEXT NOT NULL PRIMARY KEY,
    "name" TEXT NOT NULL,
    "description" TEXT,
    "color" TEXT NOT NULL DEFAULT '#3b82f6',
    "timezone" TEXT NOT NULL DEFAULT 'Asia/Jakarta',
    "isDefault" BOOLEAN NOT NULL DEFAULT false,
    "isVisible" BOOLEAN NOT NULL DEFAULT true,
    "ownerId" TEXT NOT NULL,
    "provider" TEXT NOT NULL DEFAULT 'local',
    "remoteId" TEXT,
    "remoteUrl" TEXT,
    "syncToken" TEXT,
    "ctag" TEXT,
    "lastSyncAt" TEXT,
    "syncError" TEXT,
    "createdAt" TEXT NOT NULL,
    "updatedAt" TEXT NOT NULL,
    CONSTRAINT "Calendar_ownerId_fkey" FOREIGN KEY ("ownerId") REFERENCES "User" ("id") ON DELETE CASCADE ON UPDATE CASCADE
);

CREATE TABLE IF NOT EXISTS "CalendarEvent" (
    "id" TEXT NOT NULL PRIMARY KEY,
    "calendarId" TEXT NOT NULL,
    "uid" TEXT NOT NULL,
    "etag" TEXT,
    "remoteHref" TEXT,
    "ics" TEXT,
    "title" TEXT NOT NULL,
    "description" TEXT,
    "location" TEXT,
    "startAt" TEXT NOT NULL,
    "endAt" TEXT,
    "allDay" BOOLEAN NOT NULL DEFAULT false,
    "rrule" TEXT,
    "alarms" TEXT NOT NULL DEFAULT '[]',
    "attendees" TEXT NOT NULL DEFAULT '[]',
    "status" TEXT NOT NULL DEFAULT 'CONFIRMED',
    "createdAt" TEXT NOT NULL,
    "updatedAt" TEXT NOT NULL,
    CONSTRAINT "CalendarEvent_calendarId_fkey" FOREIGN KEY ("calendarId") REFERENCES "Calendar" ("id") ON DELETE CASCADE ON UPDATE CASCADE,
    CONSTRAINT "CalendarEvent_calendarId_uid_key" UNIQUE ("calendarId", "uid")
);

CREATE TABLE IF NOT EXISTS "CalendarConnection" (
    "id" TEXT NOT NULL PRIMARY KEY,
    "ownerId" TEXT NOT NULL,
    "provider" TEXT NOT NULL DEFAULT 'google',
    "accountEmail" TEXT,
    "accessToken" TEXT,
    "refreshToken" TEXT,
    "expiresAt" TEXT,
    "scope" TEXT,
    "createdAt" TEXT NOT NULL,
    "updatedAt" TEXT NOT NULL,
    CONSTRAINT "CalendarConnection_ownerId_provider_key" UNIQUE ("ownerId", "provider"),
    CONSTRAINT "CalendarConnection_ownerId_fkey" FOREIGN KEY ("ownerId") REFERENCES "User" ("id") ON DELETE CASCADE ON UPDATE CASCADE
);

CREATE INDEX IF NOT EXISTS "Calendar_ownerId_idx" ON "Calendar"("ownerId");
CREATE INDEX IF NOT EXISTS "CalendarEvent_calendarId_startAt_idx" ON "CalendarEvent"("calendarId", "startAt");
CREATE INDEX IF NOT EXISTS "CalendarEvent_uid_idx" ON "CalendarEvent"("uid");
CREATE INDEX IF NOT EXISTS "CalendarConnection_ownerId_idx" ON "CalendarConnection"("ownerId");
