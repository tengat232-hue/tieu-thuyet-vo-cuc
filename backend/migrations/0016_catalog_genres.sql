-- Release 0.9 step 4: real genres for catalog lists/search/studio.
create table catalog.genres (
    slug text primary key,
    name text not null unique,
    sort_order int not null default 0
);
create table catalog.story_genres (
    story_id uuid not null references catalog.stories (id) on delete cascade,
    genre_slug text not null references catalog.genres (slug),
    primary key (story_id, genre_slug)
);
create index story_genres_genre_idx on catalog.story_genres (genre_slug, story_id);

insert into catalog.genres (slug, name, sort_order) values
    ('tien-hiep', 'Tiên hiệp', 1),
    ('huyen-huyen', 'Huyền huyễn', 2),
    ('kiem-hiep', 'Kiếm hiệp', 3),
    ('do-thi', 'Đô thị', 4),
    ('ngon-tinh', 'Ngôn tình', 5),
    ('trong-sinh', 'Trọng sinh', 6),
    ('he-thong', 'Hệ thống', 7),
    ('quan-su', 'Quân sự', 8),
    ('doi-thuong', 'Đời thường', 9),
    ('kinh-di', 'Kinh dị', 10),
    ('phieu-luu', 'Phiêu lưu', 11),
    ('mat-the', 'Mạt thế', 12)
on conflict (slug) do nothing;

-- Demo seed stories carry "[Genre] ..." at the start of the synopsis.
insert into catalog.story_genres (story_id, genre_slug)
select s.id, g.slug
from catalog.stories s
join catalog.genres g
  on s.synopsis like '[' || g.name || ']%'
on conflict do nothing;
