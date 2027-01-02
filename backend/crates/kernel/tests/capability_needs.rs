//! Which capabilities ask for a confirmed address and for 2FA (PL-02, DOMAIN section 4).

use kernel::Capability;

#[test]
fn needs_verified_and_needs_mfa() {
    use Capability as C;
    let verified = [
        C::CommentCreate,
        C::RatingCreate,
        C::ReportCreate,
        C::AuthorProfileCreate,
    ];
    let without_mfa = [
        C::LibraryManage,
        C::CommentCreate,
        C::RatingCreate,
        C::ReportCreate,
        C::AuthorProfileCreate,
        C::StoryCreate,
        C::StoryManageOwn,
        C::ChapterManageOwn,
        C::MediaUpload,
        C::CommentHideOwnStory,
        C::CommentReplyAsAuthor,
    ];
    for capability in C::ALL {
        assert_eq!(
            capability.needs_verified(),
            verified.contains(capability),
            "{capability}"
        );
        assert_eq!(
            capability.needs_mfa(),
            !without_mfa.contains(capability),
            "{capability}"
        );
    }
}
