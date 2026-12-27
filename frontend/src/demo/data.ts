/**
 * Release 0.9 sample data (issue #364). Everything invented; slugs match the
 * `vocuc seed-demo` stories so real API rows can borrow cover art/genre here
 * until the API carries them. Steps 3–5 replace this folder piece by piece.
 * Any page showing values from here marks itself "Dữ liệu mẫu".
 */
export type ArtKind = "mountain" | "wave" | "stars" | "city";

export type DemoStory = {
  slug: string;
  title: string;
  author: string;
  genre: string;
  rating: string;
  reads: string;
  art: ArtKind;
  c1: string;
  c2: string;
  chapters: number;
  synopsis: string;
  tags: string[];
  updated: string;
};

export const demoStories: DemoStory[] = [
  {
    slug: "vong-xoay-tren-co-tay", title: "Vòng Xoay Trên Cổ Tay", author: "Lâm Phong", genre: "Tiên hiệp",
    rating: "4.9", reads: "128K", art: "mountain", c1: "#0B3D4A", c2: "#1193A5", chapters: 17,
    synopsis: "Một thanh kiếm gãy, một vòng vô cực khắc trên cổ tay. Lâm Phong từ phế vật bị trục xuất khỏi tông môn, từng bước đạp lên cửu thiên — nơi mỗi chương là một vòng xoay mới của số mệnh, và không ai biết vòng cuối cùng sẽ dừng ở đâu.",
    tags: ["Tu tiên", "Kiếm đạo", "Nghịch thiên", "Tông môn"], updated: "2 phút trước",
  },
  {
    slug: "ngai-vang-lan-thu-hai", title: "Ngai Vàng Lần Thứ Hai", author: "Trần Mặc", genre: "Trọng sinh",
    rating: "4.8", reads: "96K", art: "stars", c1: "#4A3507", c2: "#C19A3D", chapters: 18,
    synopsis: "Đế vương ngã xuống nơi điện vàng, tỉnh lại ở tuổi mười bảy — khi mọi sai lầm còn chưa kịp xảy ra. Lần này, hắn thề giữ lấy giang sơn và người con gái đã vì hắn mà chết.",
    tags: ["Trọng sinh", "Cung đình", "Báo thù"], updated: "9 phút trước",
  },
  {
    slug: "hop-kim-cham-xuong-pho", title: "Hộp Kim Châm Xuống Phố", author: "Diệp Phàm", genre: "Đô thị",
    rating: "4.8", reads: "88K", art: "city", c1: "#0E3B24", c2: "#1E7B4B", chapters: 15,
    synopsis: "Mười năm học y trên núi, Diệp Phàm xuống phố với một hộp kim châm và lời dặn của sư phụ: cứu người trước, hỏi tiền sau. Nhưng thành phố này không đơn giản như lời sư phụ kể.",
    tags: ["Đô thị", "Y thuật", "Hài hước"], updated: "16 phút trước",
  },
  {
    slug: "ba-tram-nam-sau-loi-hua", title: "Ba Trăm Năm Sau Lời Hứa", author: "Hàn Lập", genre: "Huyền huyễn",
    rating: "4.7", reads: "81K", art: "stars", c1: "#2A0A4A", c2: "#7C3AED", chapters: 16,
    synopsis: "Người đứng đầu ma đạo bị vây giết, hồn phách trôi về ba trăm năm trước. Hắn quyết định lần này sẽ không làm ma nữa — hoặc ít nhất, làm một ma tôn biết giữ lời hứa.",
    tags: ["Huyền huyễn", "Ma đạo", "Trọng sinh"], updated: "23 phút trước",
  },
  {
    slug: "hop-dong-ca-phe-it-duong", title: "Hợp Đồng Cà Phê Ít Đường", author: "Tô Thanh", genre: "Ngôn tình",
    rating: "4.7", reads: "76K", art: "city", c1: "#5C1030", c2: "#DB2777", chapters: 12,
    synopsis: "Hợp đồng hôn nhân một năm, điều khoản rõ ràng, không được yêu. Nhưng vị tổng tài lạnh lùng ấy lại nhớ rõ cô thích uống cà phê ít đường — và điều khoản thì không cấm nhớ.",
    tags: ["Ngôn tình", "Hợp đồng", "Ngọt sủng"], updated: "31 phút trước",
  },
  {
    slug: "nguoi-tro-ve-sau-muoi-nam", title: "Người Trở Về Sau Mười Năm", author: "Tiêu Viêm", genre: "Đô thị",
    rating: "4.6", reads: "70K", art: "mountain", c1: "#4A0F0F", c2: "#B42318", chapters: 14,
    synopsis: "Người lính trở về quê nhà sau mười năm, chỉ muốn sống yên ổn bên gia đình. Tiếc là những kẻ năm xưa không cho phép anh yên ổn.",
    tags: ["Đô thị", "Trở về", "Gia đình"], updated: "44 phút trước",
  },
  {
    slug: "nhiem-vu-moi-buoi-sang", title: "Nhiệm Vụ Mỗi Buổi Sáng", author: "Phương Hàn", genre: "Hệ thống",
    rating: "4.6", reads: "65K", art: "wave", c1: "#083049", c2: "#0284C7", chapters: 20,
    synopsis: "Một hệ thống kỳ lạ giao nhiệm vụ mỗi ngày: hôm nay quét sân, ngày mai cứu người. Phương Hàn càng làm càng mạnh, mà hệ thống thì càng lúc càng giống một người bạn cũ.",
    tags: ["Hệ thống", "Nhiệm vụ", "Thăng cấp"], updated: "52 phút trước",
  },
  {
    slug: "thanh-kiem-go-cua-cha", title: "Thanh Kiếm Gỗ Của Cha", author: "Cố Trường Ca", genre: "Kiếm hiệp",
    rating: "4.9", reads: "61K", art: "wave", c1: "#0A3330", c2: "#0F766E", chapters: 20,
    synopsis: "Kiếm khách trẻ rời thôn nhỏ, mang theo thanh kiếm gỗ của cha và một câu hỏi: kiếm đạo rốt cuộc là để giết người hay để giữ người?",
    tags: ["Kiếm hiệp", "Giang hồ", "Trưởng thành"], updated: "1 giờ trước",
  },
  {
    slug: "quan-nuoc-ben-ben-song", title: "Quán Nước Bên Bến Sông", author: "Nguyễn Thu Hằng", genre: "Đời thường",
    rating: "4.8", reads: "42K", art: "wave", c1: "#3E4A2A", c2: "#8A9A5B", chapters: 8,
    synopsis: "Bến sông quê, một quán nước nhỏ và những người đi xa trở về. Câu chuyện chậm rãi về quê nhà, về những điều tưởng đã mất mà hóa ra vẫn chờ ở đó.",
    tags: ["Đời thường", "Quê hương", "Chữa lành"], updated: "2 giờ trước",
  },
  {
    slug: "chiec-o-mua-mua", title: "Chiếc Ô Mùa Mưa", author: "Mai Anh", genre: "Ngôn tình",
    rating: "4.7", reads: "38K", art: "city", c1: "#2E4453", c2: "#6B93A8", chapters: 10,
    synopsis: "Mùa mưa năm ấy, cô chủ tiệm sách cũ gặp chàng kiến trúc sư ghé trú mưa mỗi chiều. Hai người, một chiếc ô, và cả phố nhỏ làm chứng.",
    tags: ["Ngôn tình", "Nhẹ nhàng", "Phố nhỏ"], updated: "3 giờ trước",
  },
  {
    slug: "tieng-go-cua-luc-ba-gio", title: "Tiếng Gõ Cửa Lúc Ba Giờ", author: "Vũ Hoài Nam", genre: "Kinh dị",
    rating: "4.5", reads: "29K", art: "stars", c1: "#14181B", c2: "#4A5560", chapters: 6,
    synopsis: "Trạm kiểm lâm trên đỉnh núi, bảy đêm mất liên lạc, và tiếng gõ cửa lúc ba giờ sáng. Ai đang ở ngoài kia, giữa rừng không bóng người?",
    tags: ["Kinh dị", "Bí ẩn", "Sinh tồn"], updated: "5 giờ trước",
  },
  {
    slug: "ban-do-ve-tay-cua-ong", title: "Bản Đồ Vẽ Tay Của Ông", author: "Phạm Quốc Bảo", genre: "Phiêu lưu",
    rating: "4.6", reads: "24K", art: "mountain", c1: "#5A3418", c2: "#C97B3D", chapters: 5,
    synopsis: "Đoàn thương nhân trẻ vượt sa mạc và biển cả để tìm con đường tơ lụa mới, mang theo bản đồ vẽ tay của ông nội và niềm tin rằng phía đông luôn có bình minh.",
    tags: ["Phiêu lưu", "Hành trình", "Lịch sử"], updated: "8 giờ trước",
  },
];

export const demoBySlug = new Map(demoStories.map((s) => [s.slug, s]));

/** Genre constellation of prototypes/genre.html: name, sample count, colour, x%, y%, size. */
export const demoGenres = [
  { name: "Tiên hiệp", count: 18400, color: "#0B5A68", x: 16, y: 30, size: 104 },
  { name: "Ngôn tình", count: 15200, color: "#8E2A4E", x: 36, y: 58, size: 94 },
  { name: "Đô thị", count: 12800, color: "#14532D", x: 55, y: 26, size: 86 },
  { name: "Huyền huyễn", count: 11900, color: "#3B1D6E", x: 73, y: 55, size: 82 },
  { name: "Kiếm hiệp", count: 8600, color: "#0E4A56", x: 88, y: 28, size: 72 },
  { name: "Trọng sinh", count: 7400, color: "#7A5410", x: 26, y: 82, size: 68 },
  { name: "Hệ thống", count: 6900, color: "#0B3D66", x: 62, y: 84, size: 64 },
  { name: "Mạt thế", count: 4200, color: "#7A1F1F", x: 90, y: 78, size: 56 },
] as const;

export const genreLinks: [number, number][] = [
  [0, 1], [1, 2], [2, 3], [3, 4], [1, 5], [3, 6], [4, 7], [2, 6], [0, 2],
];

/** Bookshelf: only the 5 most recently read (owner rule). */
export const demoShelf = [
  { slug: "vong-xoay-tren-co-tay", currentChapter: 12, progress: 71, lastRead: "2 giờ trước" },
  { slug: "thanh-kiem-go-cua-cha", currentChapter: 9, progress: 45, lastRead: "Hôm qua" },
  { slug: "hop-dong-ca-phe-it-duong", currentChapter: 11, progress: 92, lastRead: "Hôm qua" },
  { slug: "quan-nuoc-ben-ben-song", currentChapter: 3, progress: 38, lastRead: "3 ngày trước" },
  { slug: "nhiem-vu-moi-buoi-sang", currentChapter: 5, progress: 25, lastRead: "Tuần trước" },
] as const;

export const demoChapterText: string[] = [
  "Đêm mưa ấy, Lâm Phong đứng dưới chân núi Thanh Vân, nhìn cánh cổng tông môn khép lại sau lưng. Mười năm tu luyện, đổi lại một câu “phế vật” và thanh kiếm gãy bị ném xuống vực sâu.",
  "Hắn không khóc. Cổ tay trái, nơi vòng vô cực khắc sâu vào da thịt từ ngày sinh ra, bỗng nóng lên như có một sợi chỉ vàng đang chảy trong huyết mạch.",
  "“Kiếm gãy thì sao?” Hắn nhặt nửa thanh kiếm còn lại, mũi kiếm chỉ xuống đất. “Vòng này chưa khép, ta chưa thua.”",
  "Gió núi thổi qua, mưa tạt vào mặt. Trong tiếng mưa, hắn nghe thấy một âm thanh rất khẽ — như tiếng một sợi dây đàn bị gảy ở nơi xa xăm, vọng qua chín tầng trời.",
  "Ba năm sau, tại đại hội tông môn, một thiếu niên áo vải bước lên đài. Không ai nhận ra hắn, cho đến khi vòng vô cực trên cổ tay sáng lên, và nửa thanh kiếm gãy trong tay hắn ngân lên tiếng kiếm ý đầu tiên.",
  "“Lâm Phong?” Trưởng lão chủ trì đứng bật dậy. “Ngươi… ngươi đã bị trục xuất!”",
  "Thiếu niên mỉm cười, mũi kiếm vẽ một vòng tròn hoàn hảo trong không khí. “Ta trở về để khép vòng này.”",
  "Kiếm ý thành hình — không phải một đường thẳng, mà là một vòng vô cực xoay tròn, nuốt trọn mọi đòn tấn công, rồi trả lại gấp đôi. Cả quảng trường lặng đi.",
  "Đó là ngày vòng xoay thứ hai mở ra. Và cũng là ngày cửu thiên bắt đầu nhớ đến cái tên Lâm Phong.",
];

export const demoStudio = {
  author: "Lâm Phong",
  mySlugs: ["vong-xoay-tren-co-tay", "thanh-kiem-go-cua-cha", "ba-tram-nam-sau-loi-hua", "ngai-vang-lan-thu-hai"],
  heat: [42, 48, 45, 52, 58, 54, 96, 62, 68, 64, 72, 78, 84],
  today: [
    { label: "Lượt đọc", value: "18.420", delta: "▲ 12%" },
    { label: "Người theo dõi mới", value: "+214", delta: "▲ 8%" },
    { label: "Bình luận", value: "96", delta: "▲ 21%" },
  ],
  comments: [
    { who: "Độc giả Vô Danh", text: "Đoạn vòng xoay thứ hai đỉnh thật sự!", where: "Chương mới nhất · 4 phút trước" },
    { who: "Mèo Đọc Truyện", text: "Tác giả ơi ra chương nhanh lên ạ", where: "Chương mới nhất · 11 phút trước" },
    { who: "Kiếm Khách 99", text: "Chờ màn đối đầu cửu thiên", where: "Chương trước · 26 phút trước" },
  ],
  draftTitle: "Vòng xoay thứ ba",
  draftBody:
    "Cửu thiên không có đêm. Lâm Phong đứng trên đỉnh núi vô danh, nhìn vòng vô cực trên cổ tay xoay chậm — lần này, nó không sáng lên vì kiếm ý, mà vì một nhịp tim khác đang đập cùng tần số. “Ngươi cũng cảm nhận được sao?” Một giọng nói vang lên sau lưng, quen thuộc đến mức hắn không dám quay đầu.",
};

export const demoAdmin = {
  kpis: [
    { label: "ĐỘC GIẢ ĐANG ONLINE", value: 1284, delta: "▲ 9% so với hôm qua", up: true },
    { label: "LƯỢT ĐỌC HÔM NAY", value: 184203, delta: "▲ 12% so với hôm qua", up: true },
    { label: "CHƯƠNG MỚI HÔM NAY", value: 342, delta: "▲ 5% so với hôm qua", up: true },
    { label: "CHỜ KIỂM DUYỆT", value: 17, delta: "● cần xử lý trong 2 giờ", up: false },
  ],
  hourly: [18, 14, 10, 8, 9, 12, 20, 32, 44, 52, 58, 63, 70, 76, 82, 88, 94, 100, 92, 80, 64, 46, 30, 21],
  queue: [
    { slug: "vong-xoay-tren-co-tay", title: "Chương mới · Vòng xoay thứ ba", meta: "Lâm Phong · 2 phút trước" },
    { slug: "hop-kim-cham-xuong-pho", title: "Truyện mới · Hộp Kim Châm Xuống Phố", meta: "Diệp Phàm · 14 phút trước" },
    { slug: "hop-dong-ca-phe-it-duong", title: "Chương mới · Tổng tài trở về", meta: "Tô Thanh · 31 phút trước" },
    { slug: "nhiem-vu-moi-buoi-sang", title: "Báo cáo bình luận · spam liên kết", meta: "Hệ thống tự động · 48 phút trước" },
  ],
  feed: [
    "Lâm Phong vừa đăng chương mới",
    "Độc giả Vô Danh bình luận ở Vòng Xoay Trên Cổ Tay",
    "214 người theo dõi Vòng Xoay Trên Cổ Tay trong 1 giờ",
    "Diệp Phàm tạo truyện mới",
    "Hệ thống sao lưu dữ liệu thành công",
    "Tô Thanh đăng chương mới",
  ],
};

/** First 3 chapters written out for 4 stories (owner addendum); seed-demo carries the same text. */
export const demoChapters: Record<string, { title: string; paragraphs: string[] }[]> = {
  "vong-xoay-tren-co-tay": [
    {
      "title": "Cánh cổng khép lại",
      "paragraphs": [
        "Đêm mưa ấy, Lâm Phong đứng dưới chân núi Thanh Vân, nhìn cánh cổng tông môn khép lại sau lưng. Mười năm tu luyện, đổi lại một câu “phế vật” và thanh kiếm gãy bị ném xuống vực sâu.",
        "Hắn không khóc. Cổ tay trái, nơi vòng xoáy khắc sâu vào da thịt từ ngày sinh ra, bỗng nóng lên như có một sợi chỉ vàng đang chảy trong huyết mạch.",
        "“Kiếm gãy thì sao?” Hắn nhặt nửa thanh kiếm còn lại, mũi kiếm chỉ xuống đất. “Vòng này chưa khép, ta chưa thua.”"
      ]
    },
    {
      "title": "Nửa thanh kiếm",
      "paragraphs": [
        "Ba năm ở thôn dưới núi, Lâm Phong mài nửa thanh kiếm mỗi buổi sáng. Người trong thôn chỉ thấy một thanh niên trầm lặng chẻ củi thuê, không ai biết mỗi nhát chẻ đều là một đường kiếm.",
        "Đêm nọ, vòng xoáy trên cổ tay tự xoay một vòng trọn vẹn. Nửa thanh kiếm ngân lên, chém đứt sợi mưa đang rơi trước mặt thành hai nửa không chạm đất.",
        "Lão thợ rèn đầu thôn nhìn hồi lâu rồi nói: “Kiếm ý của ngươi không nằm ở lưỡi kiếm. Nó nằm ở chỗ ngươi không chịu buông.”"
      ]
    },
    {
      "title": "Đại hội tông môn",
      "paragraphs": [
        "Tại đại hội tông môn, một thiếu niên áo vải bước lên đài. Không ai nhận ra hắn, cho đến khi vòng xoáy trên cổ tay sáng lên và nửa thanh kiếm gãy ngân lên tiếng kiếm ý đầu tiên.",
        "“Lâm Phong?” Trưởng lão chủ trì đứng bật dậy. “Ngươi… ngươi đã bị trục xuất!” Thiếu niên mỉm cười, mũi kiếm vẽ một vòng tròn hoàn hảo trong không khí.",
        "“Ta trở về để khép vòng này.” Kiếm ý thành hình — không phải một đường thẳng, mà là một vòng xoáy nuốt trọn mọi đòn tấn công rồi trả lại gấp đôi. Cả quảng trường lặng đi."
      ]
    }
  ],
  "hop-kim-cham-xuong-pho": [
    {
      "title": "Xuống núi",
      "paragraphs": [
        "Diệp Phàm xuống núi vào một buổi sáng đầy sương, hộp kim châm đeo sau lưng, trong túi chỉ có ba đồng tiền và lời dặn của sư phụ: cứu người trước, hỏi tiền sau.",
        "Xe buýt vào thành phố chật kín người. Một bà cụ ngất ngay cạnh ghế của cậu, cả xe hoảng loạn, chỉ có Diệp Phàm bình tĩnh mở hộp kim, châm ba huyệt trong chưa đầy một phút.",
        "Bà cụ tỉnh lại, nắm tay cậu không buông: “Cháu là bác sĩ à? Bệnh viện nhà bà đang thiếu người như cháu đấy.”"
      ]
    },
    {
      "title": "Phòng cấp cứu",
      "paragraphs": [
        "Bệnh viện thành phố không nhận người không bằng cấp, dù bà cụ có nói thế nào. Diệp Phàm đành ngồi ở ghế đá trước cổng, ai đi qua đau ở đâu cậu chỉ cách day huyệt ở đó.",
        "Đến chiều, một ca cấp cứu bị trả về vì hết giường. Diệp Phàm bước tới, xin mười phút. Mười phút sau bệnh nhân mở mắt, và vị trưởng khoa đứng lặng nhìn hộp kim châm cũ kỹ.",
        "“Cậu học ở đâu?” Trưởng khoa hỏi. Diệp Phàm gãi đầu: “Trên núi ạ. Sư phụ cháu bảo, y thuật mà không cứu được người thì chỉ là trò múa kim.”"
      ]
    },
    {
      "title": "Lời dặn của sư phụ",
      "paragraphs": [
        "Tin đồn về chàng trai châm cứu trước cổng bệnh viện lan khắp khu phố. Người xếp hàng dài hơn mỗi ngày, mà Diệp Phàm vẫn không lấy tiền của người nghèo.",
        "Một công ty dược tìm đến, đề nghị mua lại “bí quyết” với giá đủ mua cả quả núi. Cậu lắc đầu: “Sư phụ cháu dặn, kim châm cứu người, không cứu túi tiền.”",
        "Tối đó cậu viết thư lên núi, kể hết mọi chuyện. Cuối thư cậu hỏi: “Sư phụ, thành phố này bệnh nhiều hơn núi mình. Cháu ở lại thêm một thời gian, được không?”"
      ]
    }
  ],
  "hop-dong-ca-phe-it-duong": [
    {
      "title": "Điều khoản thứ bảy",
      "paragraphs": [
        "Hợp đồng hôn nhân dày mười hai trang. Tô Thanh đọc kỹ từng dòng, rồi dừng ở điều khoản thứ bảy: không được yêu đối phương trong thời hạn một năm.",
        "“Điều khoản này thừa,” cô nói. Vị tổng tài đối diện ngẩng lên khỏi tập hồ sơ: “Thừa hay không, ký rồi sẽ biết.” Anh ta đẩy ly cà phê về phía cô — ít đường, đúng khẩu vị cô chưa từng nói ra.",
        "Cô ký. Ngoài cửa sổ, mưa bắt đầu rơi trên thành phố, và một năm bắt đầu đếm ngược."
      ]
    },
    {
      "title": "Cà phê ít đường",
      "paragraphs": [
        "Sống chung một mái nhà, Tô Thanh phát hiện người đàn ông lạnh lùng ấy có những thói quen rất nhỏ: xếp dép ngay ngắn, tưới cây lúc sáu giờ, và luôn pha hai ly cà phê.",
        "“Anh nhớ khẩu vị của tôi từ khi nào?” cô hỏi. Anh ta đáp không nhìn lên: “Từ buổi ký hợp đồng. Tôi nhớ mọi thứ thuộc về… hợp đồng.”",
        "Cô cười, không vạch trần. Nhưng tối đó, cô lén sửa điều khoản thứ bảy trong bản sao của mình thành một dấu hỏi."
      ]
    },
    {
      "title": "Một năm đếm ngược",
      "paragraphs": [
        "Còn ba mươi ngày nữa là hết hạn hợp đồng. Tô Thanh bắt đầu dọn dần sách của mình vào thùng, chậm đến mức chính cô cũng nhận ra mình đang trì hoãn.",
        "Anh ta đứng ở cửa thư viện, nhìn thùng sách hồi lâu: “Điều khoản cuối cùng, em đọc chưa?” Cô lắc đầu. Anh ta đưa bản hợp đồng, trang cuối có một dòng viết tay.",
        "“Hết hạn thì gia hạn vô thời hạn, nếu cả hai cùng muốn.” Ngoài kia mưa lại rơi, và lần này cô pha cà phê — hai ly, ít đường."
      ]
    }
  ],
  "thanh-kiem-go-cua-cha": [
    {
      "title": "Rời thôn nhỏ",
      "paragraphs": [
        "Cố Trường Ca rời thôn vào ngày lúa chín, mang theo thanh kiếm gỗ cha đẽo năm cậu mười tuổi và một câu hỏi chưa có lời đáp: kiếm đạo là để giết người hay để giữ người?",
        "Mẹ gói cho cậu nắm cơm và chiếc khăn thêu hoa sen. “Đi đến đâu cũng nhớ đường về,” bà dặn. Cậu vái ba vái trước sân nhà rồi bước qua cầu tre.",
        "Con đường đất dẫn ra giang hồ dài hơn cậu tưởng. Nhưng thanh kiếm gỗ trên lưng nhẹ như một lời hứa."
      ]
    },
    {
      "title": "Quán trọ bên sông",
      "paragraphs": [
        "Đêm đầu tiên xa nhà, quán trọ bên sông đông khách giang hồ. Một kiếm khách trẻ cười thanh kiếm gỗ của cậu: “Kiếm này chém được ai?”",
        "Chưa dứt lời, bọn cướp ập vào quán. Cố Trường Ca không rút kiếm gỗ để chém — cậu dùng nó gạt đổ ngọn đèn, kéo bà chủ quán ra sau quầy, và đỡ một nhát dao bằng chính vỏ kiếm.",
        "Khi quan binh tới nơi, kiếm khách trẻ kia chắp tay: “Kiếm của huynh không chém người. Nó giữ người. Tại hạ phục.”"
      ]
    },
    {
      "title": "Câu trả lời đầu tiên",
      "paragraphs": [
        "Sáng hôm sau, bà chủ quán nhất quyết không lấy tiền trọ, còn gói thêm bánh cho cậu mang đi. “Kiếm khách tốt bụng,” bà nói, “đi đâu cũng có người thương.”",
        "Cố Trường Ca đi dọc bờ sông, nghĩ về câu hỏi của cha. Có lẽ đáp án không nằm ở cuối con đường, mà ở từng người cậu giữ được dọc đường.",
        "Cậu rút kiếm gỗ, vẽ một đường kiếm chậm rãi trong gió sớm. Lần đầu tiên, thanh kiếm gỗ nghe như có tiếng ngân rất khẽ."
      ]
    }
  ]
};
