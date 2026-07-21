diesel::table! {
    use diesel::sql_types::*;
    use diesel::sql_types::Jsonb;

    weibo_weiboauthor (uid) {
        uid -> Text,
        name -> Nullable<Text>,
        domain -> Nullable<Text>,
        num_followers -> Nullable<Integer>,
        num_following -> Nullable<Integer>,
        gender -> Nullable<Integer>,
        icons -> Array<Jsonb>,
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
