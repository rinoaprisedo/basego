package storage

import (
	"fmt"
	"io"
	"mime/multipart"
	"net/http"
	"os"
	"path/filepath"
	"strings"

	"github.com/google/uuid"
)

// LocalStorage stores files on the local disk, outside the webroot.
type LocalStorage struct {
	BasePath string
	BaseURL  string
	MaxSize  int64
}

func NewLocalStorage(basePath, baseURL string, maxSize int64) *LocalStorage {
	_ = os.MkdirAll(basePath, 0o750)
	return &LocalStorage{BasePath: basePath, BaseURL: baseURL, MaxSize: maxSize}
}

func (s *LocalStorage) Upload(file multipart.File, header *multipart.FileHeader, folder string) (string, error) {
	if header.Size > s.MaxSize {
		return "", fmt.Errorf("file exceeds max size of %d bytes", s.MaxSize)
	}

	buf := make([]byte, 512)
	n, err := file.Read(buf)
	if err != nil && err != io.EOF {
		return "", err
	}
	contentType := http.DetectContentType(buf[:n])
	if !allowedMimeTypes[contentType] {
		return "", fmt.Errorf("unsupported file type: %s", contentType)
	}
	if _, err := file.Seek(0, io.SeekStart); err != nil {
		return "", err
	}

	// Never trust the client-supplied extension: /uploads is served by
	// extension, so "x.html" holding PNG magic bytes would be served as HTML.
	ext := allowedExt[contentType]
	filename := uuid.New().String() + ext

	dir := filepath.Join(s.BasePath, folder)
	if err := os.MkdirAll(dir, 0o750); err != nil {
		return "", err
	}

	relPath := filepath.Join(folder, filename)
	destPath := filepath.Join(s.BasePath, relPath)

	out, err := os.Create(destPath)
	if err != nil {
		return "", err
	}
	defer out.Close()

	if _, err := io.Copy(out, file); err != nil {
		return "", err
	}

	return filepath.ToSlash(relPath), nil
}

// UploadFile stores an image like Upload, or a document whose extension is in
// allowedFileExt as "<uuid>_<original name>.<ext>".
func (s *LocalStorage) UploadFile(file multipart.File, header *multipart.FileHeader, folder string) (string, error) {
	ext := strings.ToLower(filepath.Ext(header.Filename))
	if !allowedFileExt[ext] {
		return s.Upload(file, header, folder)
	}
	if header.Size > s.MaxSize {
		return "", fmt.Errorf("file exceeds max size of %d bytes", s.MaxSize)
	}
	base := strings.TrimSuffix(filepath.Base(header.Filename), filepath.Ext(header.Filename))
	base = strings.Map(func(r rune) rune {
		if r == '-' || r == '_' || r == ' ' || r == '.' || r >= '0' && r <= '9' || r >= 'a' && r <= 'z' || r >= 'A' && r <= 'Z' {
			return r
		}
		return '_'
	}, base)
	if len(base) > 80 {
		base = base[:80]
	}
	dir := filepath.Join(s.BasePath, folder)
	if err := os.MkdirAll(dir, 0o750); err != nil {
		return "", err
	}
	relPath := filepath.Join(folder, uuid.New().String()+"_"+base+ext)
	out, err := os.Create(filepath.Join(s.BasePath, relPath))
	if err != nil {
		return "", err
	}
	defer out.Close()
	if _, err := io.Copy(out, file); err != nil {
		return "", err
	}
	return filepath.ToSlash(relPath), nil
}

func (s *LocalStorage) Delete(path string) error {
	full := filepath.Join(s.BasePath, path)
	if err := os.Remove(full); err != nil && !os.IsNotExist(err) {
		return err
	}
	return nil
}

func (s *LocalStorage) GetURL(path string) string {
	return strings.TrimRight(s.BaseURL, "/") + "/" + strings.TrimLeft(path, "/")
}

func (s *LocalStorage) Open(rel string) (*Object, error) {
	// Rooted clean so "../" can't climb out of BasePath.
	full := filepath.Join(s.BasePath, filepath.FromSlash(filepath.ToSlash(filepath.Clean("/"+rel))))
	f, err := os.Open(full)
	if err != nil {
		if os.IsNotExist(err) {
			return nil, ErrNotFound
		}
		return nil, err
	}
	info, err := f.Stat()
	if err != nil || info.IsDir() {
		f.Close()
		return nil, ErrNotFound
	}
	return &Object{Body: f, Size: info.Size(), ModTime: info.ModTime()}, nil
}
