ALTER TABLE items ADD COLUMN scale REAL;
CREATE INDEX idx_items_section ON items(section_id, last_used_at DESC, id DESC) WHERE section_id IS NOT NULL;
CREATE INDEX idx_items_unread ON items(last_used_at DESC, id DESC) WHERE ocr_status = 'pending';
UPDATE items SET ocr_status = 'pending' WHERE image_path IS NOT NULL AND ocr_status = 'none';
