-- 0002_seed_genres.sql — ~29 Vietnamese genres in a 2-level tree.
-- Controlled vocabulary: authors pick from this list; only admins change it.

-- Level 1: parent groups
INSERT INTO genres (id, name, slug, parent_id, description, sort_order) VALUES
('f1088f42-ba2b-4d01-8543-9fb440e279ab', 'Tiên Hiệp', 'tien-hiep', NULL, 'Tu chân, kiếm hiệp, huyền huyễn phương Đông', 10),
('93e624e9-678f-45b9-a8de-390da09ac3f8', 'Huyền Ảo', 'huyen-ao', NULL, 'Dị giới, tây huyễn, ma pháp', 20),
('15b9cdc1-5a1e-4d27-a879-871e51fccbf1', 'Hiện Thực', 'hien-thuc', NULL, 'Đô thị, ngôn tình đời thường', 30),
('097c6c79-e066-42d9-8664-b55c273ad43d', 'Đam Mỹ & Bách Hợp', 'dam-my-bach-hop', NULL, 'Tình cảm đồng giới', 40),
('fc5433ed-d6f8-468c-9d85-1cd0c09a370f', 'Khoa Học & Game', 'khoa-hoc-game', NULL, 'Khoa huyễn, võng du', 50),
('9d1dac4f-2331-4cf9-8279-f99e81842425', 'Lịch Sử & Chiến Tranh', 'lich-su-chien-tranh', NULL, 'Lịch sử, quân sự, xuyên không', 60),
('bbbdc2ef-7c96-4446-8397-1bf07a61fb92', 'Khác', 'khac', NULL, 'Các thể loại còn lại', 70);

-- Level 2: Tiên Hiệp
INSERT INTO genres (id, name, slug, parent_id, description, sort_order) VALUES
('3c53ca6d-2487-43ed-a116-434e3bfb34f4', 'Tu Tiên', 'tu-tien', 'f1088f42-ba2b-4d01-8543-9fb440e279ab', 'Tu luyện thành tiên', 11),
('44c05b13-752f-4a09-bdae-ad1a0771f877', 'Kiếm Hiệp', 'kiem-hiep', 'f1088f42-ba2b-4d01-8543-9fb440e279ab', 'Võ hiệp giang hồ', 12),
('d960097f-daec-41c1-9ba4-90ddc8093e34', 'Huyền Huyễn', 'huyen-huyen', 'f1088f42-ba2b-4d01-8543-9fb440e279ab', 'Huyền huyễn phương Đông', 13);

-- Level 2: Huyền Ảo
INSERT INTO genres (id, name, slug, parent_id, description, sort_order) VALUES
('e57a2ef0-2f88-4673-aceb-1a7608928fe6', 'Dị Giới', 'di-gioi', '93e624e9-678f-45b9-a8de-390da09ac3f8', 'Xuyên đến thế giới khác', 21),
('f725525e-6d23-478a-bbad-436f7708d681', 'Tây Huyễn', 'tay-huyen', '93e624e9-678f-45b9-a8de-390da09ac3f8', 'Fantasy phương Tây', 22),
('b167408c-4c98-4395-97c3-74a0011b450d', 'Quỉ Dị', 'qui-di', '93e624e9-678f-45b9-a8de-390da09ac3f8', 'Linh dị, ma quái', 23),
('92b4cc38-c8e8-4f83-8e49-24ca3bfdd398', 'Ma Pháp', 'ma-phap', '93e624e9-678f-45b9-a8de-390da09ac3f8', 'Phép thuật', 24);

-- Level 2: Hiện Thực
INSERT INTO genres (id, name, slug, parent_id, description, sort_order) VALUES
('eba33c6d-deb9-47a6-b5d3-801d47f99aed', 'Đô Thị', 'do-thi', '15b9cdc1-5a1e-4d27-a879-871e51fccbf1', 'Đô thị hiện đại', 31),
('a47db9d2-4872-42ed-9294-0a8e6f1c6338', 'Ngôn Tình', 'ngon-tinh', '15b9cdc1-5a1e-4d27-a879-871e51fccbf1', 'Tình cảm lãng mạn', 32),
('c6297529-1edd-453e-813b-f263c8d7e095', 'Truyện Teen', 'truyen-teen', '15b9cdc1-5a1e-4d27-a879-871e51fccbf1', 'Tuổi học trò', 33);

-- Level 2: Đam Mỹ & Bách Hợp
INSERT INTO genres (id, name, slug, parent_id, description, sort_order) VALUES
('de83016b-2096-465a-a173-63a32be4c060', 'Đam Mỹ', 'dam-my', '097c6c79-e066-42d9-8664-b55c273ad43d', 'Nam x nam', 41),
('16444baf-faad-458d-bba6-ac9f94b55f00', 'Bách Hợp', 'bach-hop', '097c6c79-e066-42d9-8664-b55c273ad43d', 'Nữ x nữ', 42);

-- Level 2: Khoa Học & Game
INSERT INTO genres (id, name, slug, parent_id, description, sort_order) VALUES
('6a7b5e14-efea-4390-a2f5-a43291b7b49c', 'Khoa Huyễn', 'khoa-huyen', 'fc5433ed-d6f8-468c-9d85-1cd0c09a370f', 'Khoa học viễn tưởng', 51),
('6e63525f-b4df-447b-8a08-c34997c9ef06', 'Võng Du', 'vong-du', 'fc5433ed-d6f8-468c-9d85-1cd0c09a370f', 'Game online', 52);

-- Level 2: Lịch Sử & Chiến Tranh
INSERT INTO genres (id, name, slug, parent_id, description, sort_order) VALUES
('03f07479-51a7-46c4-83a0-8691e55c0bc0', 'Lịch Sử', 'lich-su', '9d1dac4f-2331-4cf9-8279-f99e81842425', 'Dã sử, lịch sử', 61),
('472bedfa-8ed9-40da-aa85-5c27850ca302', 'Quân Sự', 'quan-su', '9d1dac4f-2331-4cf9-8279-f99e81842425', 'Chiến tranh, quân đội', 62),
('50fa0742-5d47-400d-9235-60d2cf84f38e', 'Xuyên Không', 'xuyen-khong', '9d1dac4f-2331-4cf9-8279-f99e81842425', 'Xuyên về quá khứ/tương lai', 63);

-- Level 2: Khác
INSERT INTO genres (id, name, slug, parent_id, description, sort_order) VALUES
('5a4a4414-ab73-4c7f-9da2-550d37fb9ec0', 'Truyện Cười', 'truyen-cuoi', 'bbbdc2ef-7c96-4446-8397-1bf07a61fb92', 'Hài hước', 71),
('f73ad02a-fd10-48a1-a8d6-9376ecbf9038', 'Đồng Nhân', 'dong-nhan', 'bbbdc2ef-7c96-4446-8397-1bf07a61fb92', 'Fanfiction', 72),
('a1d4d6ca-f2a3-460c-92a1-32273ef40722', 'Kinh Dị', 'kinh-di', 'bbbdc2ef-7c96-4446-8397-1bf07a61fb92', 'Rùng rợn', 73),
('0914fd89-2510-4925-b9b5-6783e13f4fea', 'Trinh Thám', 'trinh-tham', 'bbbdc2ef-7c96-4446-8397-1bf07a61fb92', 'Phá án, suy luận', 74),
('2de38d94-c66d-4b28-ab3b-4bcc30cfb1ff', 'Tiểu Thuyết Phương Tây', 'tieu-thuyet-phuong-tay', 'bbbdc2ef-7c96-4446-8397-1bf07a61fb92', 'Văn học phương Tây', 75);
