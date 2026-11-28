package dev_tickets

import (
	"errors"
	"strconv"
	"strings"

	"basego/backend/modules/activity_logs"
	"basego/backend/storage"
	"basego/backend/utils"

	"github.com/gin-gonic/gin"
	"gorm.io/gorm"
)

const menu = "dev-tickets"

type Handler struct {
	db  *gorm.DB
	svc *Service
}

// NewHandler takes the private store: QC screenshots often show member data,
// so they're served through the permission-checked /files endpoint.
func NewHandler(db *gorm.DB, private storage.StorageInterface) *Handler {
	return &Handler{db: db, svc: &Service{db: db, store: private}}
}

func (h *Handler) RegisterRoutes(rg *gin.RouterGroup, guard func(menuPath, action string) gin.HandlerFunc, uploadLimiter gin.HandlerFunc) {
	g := rg.Group("/dev-tickets")
	g.GET("/meta", guard(menu, "view"), h.Meta)
	g.GET("/analytics", guard(menu, "view"), h.Analytics)
	g.GET("", guard(menu, "view"), h.List)
	g.POST("", guard(menu, "create"), h.Create)
	g.POST("/import", guard(menu, "create"), h.Import)
	g.POST("/attachments", guard(menu, "create"), uploadLimiter, h.Upload)
	g.POST("/comment-attachments", guard(menu, "edit"), uploadLimiter, h.UploadCommentFile)
	g.GET("/tokens", guard(menu, "view"), h.ListTokens)
	g.POST("/tokens", guard(menu, "edit"), h.CreateToken)
	g.DELETE("/tokens/:uuid", guard(menu, "edit"), h.DeleteToken)
	g.PATCH("/bulk-status", guard(menu, "edit"), h.BulkSetStatus)
	g.GET("/:number", guard(menu, "view"), h.Get)
	g.PUT("/:number", guard(menu, "edit"), h.Update)
	g.PATCH("/:number/status", guard(menu, "edit"), h.SetStatus)
	g.POST("/:number/comments", guard(menu, "edit"), h.Comment)
	g.DELETE("/:number", guard(menu, "delete"), h.Delete)
}

func respondErr(c *gin.Context, err error, fallback string) {
	var v ValidationError
	if errors.As(err, &v) {
		utils.Error(c, 400, v.Error())
		return
	}
	utils.Error(c, 500, fallback)
}

func (h *Handler) actorName(c *gin.Context) string {
	id := utils.CurrentUserID(c)
	if id == nil {
		return "Staff"
	}
	var name string
	h.db.Table("users").Select("name").Where("id = ?", *id).Scan(&name)
	if name == "" {
		return "Staff"
	}
	return name
}

func (h *Handler) find(c *gin.Context) *Ticket {
	n, err := strconv.ParseUint(c.Param("number"), 10, 64)
	if err != nil {
		utils.Error(c, 404, "tiket tidak ditemukan")
		return nil
	}
	t, err := h.svc.Find(n)
	if err != nil {
		utils.Error(c, 404, "tiket tidak ditemukan")
		return nil
	}
	return t
}

func listFilter(c *gin.Context) ListFilter {
	f := ListFilter{
		Platform: c.Query("platform"), Role: c.Query("role"), Priority: c.Query("priority"),
		Category: c.Query("category"), Module: c.Query("module"),
	}
	for _, s := range strings.Split(c.Query("status"), ",") {
		if s = strings.TrimSpace(s); s != "" {
			f.Status = append(f.Status, s)
		}
	}
	return f
}

func meta(svc *Service) (gin.H, error) {
	counts, err := svc.Counts()
	if err != nil {
		return nil, err
	}
	modules, err := svc.Modules()
	if err != nil {
		return nil, err
	}
	statuses := make([]gin.H, 0, len(Statuses))
	for _, s := range Statuses {
		statuses = append(statuses, gin.H{"value": s, "label": StatusLabels[s]})
	}
	return gin.H{
		"platforms": Platforms, "roles": Roles, "priorities": Priorities, "categories": Categories,
		"statuses": statuses, "claude_statuses": ClaudeStatuses,
		"modules": modules, "counts": counts,
	}, nil
}

// Meta godoc
// @Summary		Ticket option lists, known modules and status counts
// @Tags			dev-tickets
// @Security		SessionCookie
// @Success		200	{object}	utils.Response
// @Router			/dev-tickets/meta [get]
func (h *Handler) Meta(c *gin.Context) {
	m, err := meta(h.svc)
	if err != nil {
		utils.Error(c, 500, "gagal memuat data tiket")
		return
	}
	utils.Success(c, 200, "ok", m)
}

// Analytics godoc
// @Summary		Ticket analytics (status, priority, category, platform, module, trend)
// @Tags			dev-tickets
// @Security		SessionCookie
// @Param			days	query	int	false	"Window in days (7, 30, 90); 0 or empty = all time"
// @Success		200	{object}	utils.Response
// @Router			/dev-tickets/analytics [get]
func (h *Handler) Analytics(c *gin.Context) {
	days, _ := strconv.Atoi(c.Query("days"))
	if days < 0 || days > 365 {
		days = 0
	}
	a, err := h.svc.Analytics(days)
	if err != nil {
		utils.Error(c, 500, "gagal memuat analitik tiket")
		return
	}
	utils.Success(c, 200, "ok", a)
}

// List godoc
// @Summary		List QC tickets
// @Tags			dev-tickets
// @Security		SessionCookie
// @Param			search		query	string	false	"Ticket number (12, #12) or text"
// @Param			status		query	string	false	"Comma-separated: open,in_progress,need_info,done_dev,deployed,closed,reopen,on_hold"
// @Param			platform	query	string	false	"Platform"
// @Param			priority	query	string	false	"Priority"
// @Param			category	query	string	false	"Category"
// @Param			sort_by		query	string	false	"number|reported_on|priority|module|updated_at"
// @Success		200	{object}	utils.Response
// @Router			/dev-tickets [get]
func (h *Handler) List(c *gin.Context) {
	p := utils.GetPagination(c, "number")
	list, total, err := h.svc.List(p, listFilter(c))
	if err != nil {
		utils.Error(c, 500, "gagal memuat tiket")
		return
	}
	utils.SuccessList(c, "ok", list, utils.BuildMeta(p.Page, p.Limit, total))
}

// Get godoc
// @Summary		Get a ticket with its timeline
// @Tags			dev-tickets
// @Security		SessionCookie
// @Param			number	path	int	true	"Ticket number"
// @Success		200	{object}	utils.Response
// @Router			/dev-tickets/{number} [get]
func (h *Handler) Get(c *gin.Context) {
	t := h.find(c)
	if t == nil {
		return
	}
	comments, err := h.svc.Comments(t.ID)
	if err != nil {
		utils.Error(c, 500, "gagal memuat timeline")
		return
	}
	utils.Success(c, 200, "ok", gin.H{"ticket": t, "comments": comments})
}

// Create godoc
// @Summary		Create a QC ticket
// @Tags			dev-tickets
// @Security		SessionCookie
// @Param			body	body	TicketInput	true	"Ticket"
// @Success		201	{object}	utils.Response
// @Router			/dev-tickets [post]
func (h *Handler) Create(c *gin.Context) {
	var in TicketInput
	if err := c.ShouldBindJSON(&in); err != nil {
		utils.Error(c, 400, "invalid request payload")
		return
	}
	t, err := h.svc.Create(in, utils.CurrentUserID(c), h.actorName(c))
	if err != nil {
		respondErr(c, err, "gagal membuat tiket")
		return
	}
	activity_logs.LogActivity(utils.CurrentUserID(c), activity_logs.ActionCreate, menu, t.UUID.String(), nil, t, c.ClientIP(), c.Request.UserAgent())
	utils.Success(c, 201, "Tiket dibuat", t)
}

// Import godoc
// @Summary		Create many tickets at once (rows pasted from the QC spreadsheet)
// @Tags			dev-tickets
// @Security		SessionCookie
// @Param			body	body	object	true	"{rows: TicketInput[]}"
// @Success		201	{object}	utils.Response
// @Router			/dev-tickets/import [post]
func (h *Handler) Import(c *gin.Context) {
	var body struct {
		Rows []TicketInput `json:"rows"`
	}
	if err := c.ShouldBindJSON(&body); err != nil || len(body.Rows) > 500 {
		utils.Error(c, 400, "invalid request payload (maks 500 baris)")
		return
	}
	n, err := h.svc.Import(body.Rows, utils.CurrentUserID(c), h.actorName(c))
	if err != nil {
		respondErr(c, err, "gagal mengimpor tiket")
		return
	}
	activity_logs.LogActivity(utils.CurrentUserID(c), activity_logs.ActionCreate, menu, "import", nil, gin.H{"rows": n}, c.ClientIP(), c.Request.UserAgent())
	utils.Success(c, 201, strconv.Itoa(n)+" tiket diimpor", gin.H{"count": n})
}

// Upload godoc
// @Summary		Upload a ticket screenshot (returns the private path to put in attachments)
// @Tags			dev-tickets
// @Security		SessionCookie
// @Param			file	formData	file	true	"Image"
// @Success		201	{object}	utils.Response
// @Router			/dev-tickets/attachments [post]
func (h *Handler) Upload(c *gin.Context) {
	header, err := c.FormFile("file")
	if err != nil {
		utils.Error(c, 400, "file wajib diisi")
		return
	}
	f, err := header.Open()
	if err != nil {
		utils.Error(c, 400, "file tidak bisa dibaca")
		return
	}
	defer f.Close()
	path, err := h.svc.store.Upload(f, header, attachmentFolder)
	if err != nil {
		utils.Error(c, 400, err.Error())
		return
	}
	utils.Success(c, 201, "ok", gin.H{"path": path})
}

// UploadCommentFile godoc
// @Summary		Upload a comment attachment (image or document; returns the private path)
// @Tags			dev-tickets
// @Security		SessionCookie
// @Param			file	formData	file	true	"Image or document"
// @Success		201	{object}	utils.Response
// @Router			/dev-tickets/comment-attachments [post]
func (h *Handler) UploadCommentFile(c *gin.Context) {
	header, err := c.FormFile("file")
	if err != nil {
		utils.Error(c, 400, "file wajib diisi")
		return
	}
	f, err := header.Open()
	if err != nil {
		utils.Error(c, 400, "file tidak bisa dibaca")
		return
	}
	defer f.Close()
	path, err := h.svc.store.UploadFile(f, header, attachmentFolder)
	if err != nil {
		utils.Error(c, 400, err.Error())
		return
	}
	utils.Success(c, 201, "ok", gin.H{"path": path})
}

// Update godoc
// @Summary		Edit a ticket
// @Tags			dev-tickets
// @Security		SessionCookie
// @Param			number	path	int			true	"Ticket number"
// @Param			body	body	TicketInput	true	"Ticket"
// @Success		200	{object}	utils.Response
// @Router			/dev-tickets/{number} [put]
func (h *Handler) Update(c *gin.Context) {
	t := h.find(c)
	if t == nil {
		return
	}
	var in TicketInput
	if err := c.ShouldBindJSON(&in); err != nil {
		utils.Error(c, 400, "invalid request payload")
		return
	}
	before, after, err := h.svc.Update(t, in, h.actorName(c))
	if err != nil {
		respondErr(c, err, "gagal menyimpan tiket")
		return
	}
	activity_logs.LogActivity(utils.CurrentUserID(c), activity_logs.ActionUpdate, menu, t.UUID.String(), before, after, c.ClientIP(), c.Request.UserAgent())
	utils.Success(c, 200, "Tiket disimpan", after)
}

type StatusInput struct {
	Status string `json:"status"`
	Note   string `json:"note"`
}

// SetStatus godoc
// @Summary		Change the status of a ticket
// @Tags			dev-tickets
// @Security		SessionCookie
// @Param			number	path	int			true	"Ticket number"
// @Param			body	body	StatusInput	true	"Empty status stays unchanged"
// @Success		200	{object}	utils.Response
// @Router			/dev-tickets/{number}/status [patch]
func (h *Handler) SetStatus(c *gin.Context) {
	t := h.find(c)
	if t == nil {
		return
	}
	var in StatusInput
	if err := c.ShouldBindJSON(&in); err != nil {
		utils.Error(c, 400, "invalid request payload")
		return
	}
	before, after, err := h.svc.SetStatus(t, in.Status, in.Note, h.actorName(c), false)
	if err != nil {
		respondErr(c, err, "gagal mengubah status")
		return
	}
	activity_logs.LogActivity(utils.CurrentUserID(c), activity_logs.ActionUpdate, menu, t.UUID.String(), before, after, c.ClientIP(), c.Request.UserAgent())
	utils.Success(c, 200, "Status diubah", after)
}

// BulkStatusInput changes the status of several tickets at once.
type BulkStatusInput struct {
	Numbers []uint64 `json:"numbers"`
	Status  string   `json:"status"`
}

// BulkSetStatus godoc
// @Summary		Change the status of several tickets
// @Tags			dev-tickets
// @Security		SessionCookie
// @Param			body	body	BulkStatusInput	true	"Ticket numbers and the new status"
// @Success		200	{object}	utils.Response
// @Router			/dev-tickets/bulk-status [patch]
func (h *Handler) BulkSetStatus(c *gin.Context) {
	var in BulkStatusInput
	if err := c.ShouldBindJSON(&in); err != nil || in.Status == "" || len(in.Numbers) == 0 || len(in.Numbers) > 200 {
		utils.Error(c, 400, "pilih 1-200 tiket dan status baru")
		return
	}
	actor := h.actorName(c)
	updated := 0
	for _, n := range in.Numbers {
		t, err := h.svc.Find(n)
		if err != nil {
			continue
		}
		before, after, err := h.svc.SetStatus(t, in.Status, "", actor, false)
		if err != nil {
			respondErr(c, err, "gagal mengubah status")
			return
		}
		activity_logs.LogActivity(utils.CurrentUserID(c), activity_logs.ActionUpdate, menu, t.UUID.String(), before, after, c.ClientIP(), c.Request.UserAgent())
		updated++
	}
	utils.Success(c, 200, "Status diubah", gin.H{"updated": updated})
}

// Comment godoc
// @Summary		Add a note to the ticket timeline
// @Tags			dev-tickets
// @Security		SessionCookie
// @Param			number	path	int		true	"Ticket number"
// @Param			body	body	object	true	"{body}"
// @Success		201	{object}	utils.Response
// @Router			/dev-tickets/{number}/comments [post]
func (h *Handler) Comment(c *gin.Context) {
	t := h.find(c)
	if t == nil {
		return
	}
	var in struct {
		Body        string   `json:"body"`
		Attachments []string `json:"attachments"`
	}
	if err := c.ShouldBindJSON(&in); err != nil {
		utils.Error(c, 400, "invalid request payload")
		return
	}
	cm, err := h.svc.AddComment(t, in.Body, in.Attachments, h.actorName(c), false)
	if err != nil {
		respondErr(c, err, "gagal menyimpan komentar")
		return
	}
	utils.Success(c, 201, "ok", cm)
}

// Delete godoc
// @Summary		Delete a ticket
// @Tags			dev-tickets
// @Security		SessionCookie
// @Param			number	path	int	true	"Ticket number"
// @Success		200	{object}	utils.Response
// @Router			/dev-tickets/{number} [delete]
func (h *Handler) Delete(c *gin.Context) {
	t := h.find(c)
	if t == nil {
		return
	}
	if err := h.svc.Delete(t); err != nil {
		utils.Error(c, 500, "gagal menghapus tiket")
		return
	}
	activity_logs.LogActivity(utils.CurrentUserID(c), activity_logs.ActionDelete, menu, t.UUID.String(), t, nil, c.ClientIP(), c.Request.UserAgent())
	utils.Success(c, 200, "Tiket dihapus", nil)
}
