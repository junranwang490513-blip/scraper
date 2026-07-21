diesel::table! {
    xhs_xhsauthor (uid) {
        uid -> Text,
        name -> Nullable<Text>,
    }
}

diesel::table! {
    xhs_xhspostraw (uid) {
        uid -> Text,
        url -> Nullable<Text>,
        html -> Nullable<Text>,
        updated_at -> Text,
        status -> Text,
        author_id -> Text,
        handler_id -> Nullable<Integer>,
        task_id -> Nullable<Text>,
    }
}

diesel::joinable!(xhs_xhspostraw -> xhs_xhsauthor (author_id));

diesel::allow_tables_to_appear_in_same_query!(xhs_xhsauthor, xhs_xhspostraw,);
