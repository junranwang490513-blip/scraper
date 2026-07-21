diesel::table! {
    weibo_weiboauthor (uid) {
        uid -> Text,
        name -> Nullable<Text>,
        domain -> Nullable<Text>,
        num_followers -> Nullable<Integer>,
        num_following -> Nullable<Integer>,
        gender -> Nullable<Integer>,
        icons -> Text,
        is_muted -> Nullable<Bool>,
        is_star -> Nullable<Bool>,
        location -> Nullable<Text>,
        member_rank -> Nullable<Integer>,
        member_type -> Nullable<Integer>,
        num_received_comments -> Nullable<Integer>,
        num_received_likes -> Nullable<Integer>,
        num_received_reposts -> Nullable<Integer>,
        num_posts -> Nullable<Integer>,
        is_svip -> Nullable<Bool>,
        is_top_user -> Nullable<Bool>,
        user_type -> Nullable<Integer>,
        is_v_plus -> Nullable<Bool>,
        is_verified -> Nullable<Bool>,
        verified_reason -> Nullable<Text>,
        verified_type -> Nullable<Integer>,
        verified_type_ext -> Nullable<Integer>,
        is_vvip -> Nullable<Bool>,
    }
}

diesel::table! {
    weibo_weibopostraw (uid) {
        uid -> Text,
        task_id -> Nullable<Text>,
        author_id -> Text,
        url -> Nullable<Text>,
        content_html -> Nullable<Text>,
        repost_htmls -> Text,
        comment_htmls -> Text,
        liked_by -> Text,
        updated_at -> Timestamp,
        status -> Text,
        handler_id -> Nullable<Integer>,
    }
}

diesel::joinable!(weibo_weibopostraw -> weibo_weiboauthor (author_id));

diesel::allow_tables_to_appear_in_same_query!(weibo_weiboauthor, weibo_weibopostraw,);
