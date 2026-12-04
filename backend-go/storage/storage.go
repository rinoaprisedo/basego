package storage

import (
	"errors"
	"io"
	"mime/multipart"
	"net/http"
	"path"
	"strings"
	"time"
)

// StorageInterface abstracts file storage so a driver (local, s3, ...) can be
// swapped without touching callers. Only LocalStorage is wired up currently —
// main.go constructs it directly.
type StorageInterface interface {
	Upload(file multipart.File, header *multipart.FileHeader, folder string) (string, error)
	// UploadFile also accepts documents (see allowedFileExt); the stored name
	// keeps the original file name after a random prefix.
	UploadFile(file multipart.File, header *multipart.FileHeader, folder string) (string, error)
	Delete(path string) error
	GetURL(path string) string
	// Open returns ErrNotFound when rel doesn't exist.
	Open(rel string) (*Object, error)
}

// Object is an opened file; Body is seekable so http.ServeContent can answer
// range requests.
type Object struct {
	Body    io.ReadSeekCloser
	Size    int64
	ModTime time.Time
}

var ErrNotFound = errors.New("file not found")

// Serve writes obj as the response (Content-Type from name's extension, range
// and conditional requests handled) and closes it.
func Serve(w http.ResponseWriter, r *http.Request, obj *Object, name string) {
	defer obj.Body.Close()
	http.ServeContent(w, r, path.Base(name), obj.ModTime, obj.Body)
}

var allowedMimeTypes = map[string]bool{
	"image/jpeg": true,
	"image/png":  true,
	"image/webp": true,
}

// allowedExt maps a sniffed content type to the only extension we store it
// under.
var allowedExt = map[string]string{
	"image/jpeg": ".jpg",
	"image/png":  ".png",
	"image/webp": ".webp",
}

// allowedFileExt are the non-image types accepted by UploadFile. Anything
// that a browser could render as active content (html, svg, js) is excluded.
var allowedFileExt = map[string]bool{
	".pdf": true, ".txt": true, ".log": true, ".csv": true, ".json": true,
	".doc": true, ".docx": true, ".xls": true, ".xlsx": true, ".ppt": true, ".pptx": true,
	".zip": true, ".mp4": true, ".mov": true, ".apk": true,
}

// IsImagePath reports whether a stored path is one of the image types.
func IsImagePath(p string) bool {
	switch strings.ToLower(path.Ext(p)) {
	case ".jpg", ".png", ".webp":
		return true
	}
	return false
}
