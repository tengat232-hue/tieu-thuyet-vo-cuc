/**
 * Auto-generated OpenAPI schema stub (verify/m0-32-check only, DO NOT MERGE).
 */
export interface paths {
  "/api/v1/stories/{slug}": {
    get: {
      parameters: {
        path: {
          slug: string;
        };
      };
      responses: {
        200: {
          content: {
            "application/json": components["schemas"]["StoryDto"];
          };
        };
      };
    };
  };
  "/api/v1/stories/{slug}/chapters/{number}": {
    get: {
      parameters: {
        path: {
          slug: string;
          number: number;
        };
      };
      responses: {
        200: {
          content: {
            "application/json": components["schemas"]["ChapterDto"];
          };
        };
      };
    };
  };
}

export interface components {
  schemas: {
    AuthorDto: {
      userId: string;
      penName: string;
    };
    BlockDocument: {
      version: number;
      blocks: unknown[];
    };
    ChapterDto: {
      id: string;
      storyId: string;
      storySlug: string;
      storyTitle: string;
      number: number;
      title: string;
      publishedAt: string;
      wordCount: number;
      content: components["schemas"]["BlockDocument"];
      prev?: number | null;
      next?: number | null;
    };
    ChapterItemDto: {
      number: number;
      title: string;
      publishedAt: string;
    };
    StoryDto: {
      id: string;
      slug: string;
      title: string;
      synopsis: string;
      author: components["schemas"]["AuthorDto"];
      progress: string;
      publishedChapterCount: number;
      wordCount: number;
      lastChapterAt: string;
      chapters: components["schemas"]["ChapterItemDto"][];
    };
  };
}
