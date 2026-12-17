# Notes & Tasks Plugin

Ravaa-style notes with task management for Ravaa Drive.

## Features

- **Notebooks**: Organize notes in nested folders (Ravaa-style)
- **Markdown Notes**: Write notes in Markdown with live preview
- **Tags**: Add tags for flexible organization
- **Task Management**: Convert notes to tasks with priorities and due dates
- **Subtasks**: Break down tasks into smaller items
- **Attachments**: Attach files to notes
- **Embed Support**: Share notes via embeddable links

## Data Model

### Note (Primary Entity)

- `id`: Unique identifier
- `title`: Note title
- `content`: Markdown body
- `contentType`: markdown | html | json
- `isArchived`: Archive status
- `isPinned`: Pin to top
- `isFavorite`: Favorite status
- `isTask`: Task extension flag
- `notebookId`: Parent notebook
- `userId`: Owner

### TaskMetadata (Extension)

- `noteId`: Link to note
- `isCompleted`: Completion status
- `priority`: 0=none, 1=low, 2=medium, 3=high
- `dueDate`: Due date
- `completedAt`: Completion timestamp
- `parentTaskId`: Subtask support
- `estimatedMinutes`: Time estimate
- `actualMinutes`: Actual time spent

### Notebook

- `id`: Unique identifier
- `name`: Notebook name
- `color`: Accent color
- `parentId`: Parent notebook (tree structure)
- `userId`: Owner

### Tag

- `id`: Unique identifier
- `name`: Tag name
- `color`: Tag color
- `userId`: Owner

### Attachment

- `id`: Unique identifier
- `fileName`: Original filename
- `mimeType`: File type
- `fileSize`: Size in bytes
- `filePath`: Storage path
- `noteId`: Parent note

## API Routes

- `GET /api/notes` - List notes
- `POST /api/notes` - Create note
- `GET /api/notes/[id]` - Get note
- `PATCH /api/notes/[id]` - Update note
- `DELETE /api/notes/[id]` - Delete note
- `GET /api/notebooks` - List notebooks
- `POST /api/notebooks` - Create notebook
- `GET /api/tags` - List tags
- `POST /api/tags` - Create tag

## Pages

- `/drive/notes` - Notes list
- `/drive/notes/[id]` - Note editor
- `/drive/notebooks` - Notebook manager
- `/drive/tasks` - Task board
- `/drive/embed/notes?id=[id]` - Embeddable note view

## Development

```bash
# Install dependencies
npm install

# Type check
npx tsc --noEmit

# Build
npm run build
```

## Migration

This plugin uses the polymorphic Share model:

```sql
-- Share table supports sharing any entity type
shareableType: "note" | "file" | "folder" | "task"
shareableId: ID of the shared item
```

## Future Enhancements

- [ ] Rich text editor (Tiptap/ProseMirror)
- [ ] Note versioning
- [ ] Collaborative editing
- [ ] Import/Export (Ravaa, Evernote)
- [ ] Web clipper
- [ ] Mobile app integration
