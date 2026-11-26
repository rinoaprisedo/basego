import { useEffect } from 'react'
import { EditorContent, useEditor } from '@tiptap/react'
import StarterKit from '@tiptap/starter-kit'
import Placeholder from '@tiptap/extension-placeholder'
import { Markdown } from '@tiptap/markdown'
import { Bold, Code, Heading2, Italic, Link2, List, ListOrdered, Quote, Redo2, Strikethrough, Undo2 } from 'lucide-react'
import { cn } from '../../utils/cn'

// Content is stored as Markdown (plain text, so the API's tag stripping can't
// damage it and Claude reads it as-is). Older tickets are plain text where a
// single newline meant a line break; a trailing double space keeps that.
const toMarkdown = (text) => (text || '').replace(/([^\n ])\n(?!\n)/g, '$1  \n')

const extensions = (placeholder) => [
  StarterKit.configure({ link: { openOnClick: false, autolink: true, HTMLAttributes: { target: '_blank', rel: 'noopener noreferrer' } } }),
  Markdown,
  ...(placeholder ? [Placeholder.configure({ placeholder })] : []),
]

function Btn({ title, active, disabled, onClick, children }) {
  return (
    <button
      type="button"
      title={title}
      aria-label={title}
      disabled={disabled}
      // mousedown keeps the selection inside the editor
      onMouseDown={(e) => e.preventDefault()}
      onClick={onClick}
      className={cn(
        'flex h-7 w-7 items-center justify-center rounded text-text-secondary transition-colors hover:bg-surface-hover disabled:opacity-30',
        active && 'bg-primary/10 text-primary',
      )}
    >
      {children}
    </button>
  )
}

function Toolbar({ editor }) {
  const setLink = () => {
    const prev = editor.getAttributes('link').href || ''
    const url = window.prompt('URL tautan', prev)
    if (url === null) return
    if (url.trim() === '') editor.chain().focus().extendMarkRange('link').unsetLink().run()
    else editor.chain().focus().extendMarkRange('link').setLink({ href: url.trim() }).run()
  }
  const c = () => editor.chain().focus()
  return (
    <div className="flex flex-wrap items-center gap-0.5 border-b border-surface-border bg-surface-hover/50 px-1.5 py-1">
      <Btn title="Tebal" active={editor.isActive('bold')} onClick={() => c().toggleBold().run()}><Bold size={15} /></Btn>
      <Btn title="Miring" active={editor.isActive('italic')} onClick={() => c().toggleItalic().run()}><Italic size={15} /></Btn>
      <Btn title="Coret" active={editor.isActive('strike')} onClick={() => c().toggleStrike().run()}><Strikethrough size={15} /></Btn>
      <span className="mx-1 h-4 w-px bg-surface-border" />
      <Btn title="Judul" active={editor.isActive('heading', { level: 3 })} onClick={() => c().toggleHeading({ level: 3 }).run()}><Heading2 size={15} /></Btn>
      <Btn title="Daftar poin" active={editor.isActive('bulletList')} onClick={() => c().toggleBulletList().run()}><List size={15} /></Btn>
      <Btn title="Daftar nomor" active={editor.isActive('orderedList')} onClick={() => c().toggleOrderedList().run()}><ListOrdered size={15} /></Btn>
      <Btn title="Kutipan" active={editor.isActive('blockquote')} onClick={() => c().toggleBlockquote().run()}><Quote size={15} /></Btn>
      <Btn title="Kode" active={editor.isActive('code')} onClick={() => c().toggleCode().run()}><Code size={15} /></Btn>
      <Btn title="Tautan" active={editor.isActive('link')} onClick={setLink}><Link2 size={15} /></Btn>
      <span className="mx-1 h-4 w-px bg-surface-border" />
      <Btn title="Undo" disabled={!editor.can().undo()} onClick={() => c().undo().run()}><Undo2 size={15} /></Btn>
      <Btn title="Redo" disabled={!editor.can().redo()} onClick={() => c().redo().run()}><Redo2 size={15} /></Btn>
    </div>
  )
}

export function RichEditor({ label, value, onChange, placeholder, minHeight = 120, className }) {
  const editor = useEditor({
    extensions: extensions(placeholder),
    content: toMarkdown(value),
    contentType: 'markdown',
    onUpdate: ({ editor }) => onChange?.(editor.getMarkdown()),
    editorProps: { attributes: { class: 'rich-content px-3 py-2 text-sm text-text-primary outline-none', style: `min-height:${minHeight}px` } },
  })

  // The parent swaps the whole value when another ticket is opened; typing
  // goes the other way, so only sync when the text really differs.
  useEffect(() => {
    if (editor && (value || '') !== editor.getMarkdown()) editor.commands.setContent(toMarkdown(value), { contentType: 'markdown', emitUpdate: false })
  }, [value, editor])

  return (
    <div className={cn('flex flex-col gap-1', className)}>
      {label && <label className="text-xs font-medium uppercase tracking-[.05em] text-text-secondary">{label}</label>}
      <div className="overflow-hidden rounded-md border-[1.5px] border-surface-border bg-field transition-colors focus-within:border-primary">
        {editor && <Toolbar editor={editor} />}
        <EditorContent editor={editor} />
      </div>
    </div>
  )
}

// Read-only rendering of the same Markdown (schema-based: no raw HTML).
export function RichText({ value, className }) {
  const editor = useEditor({
    extensions: extensions(),
    content: toMarkdown(value),
    contentType: 'markdown',
    editable: false,
    editorProps: { attributes: { class: 'rich-content text-sm leading-relaxed text-text-primary' } },
  })
  useEffect(() => {
    if (editor) editor.commands.setContent(toMarkdown(value), { contentType: 'markdown', emitUpdate: false })
  }, [value, editor])
  return <EditorContent editor={editor} className={className} />
}
