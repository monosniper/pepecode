# Тесты старого редактора и их проверка в новом

Временная таблица П24: удаляется при переключении вместе со старым редактором. Сверка - `tools/tests-map.sh`.

Ответ - имена тестов `pepe-next` (`cargo test -p pepe-next --lib -- --list`) или записи `replay/<имя>.txt` через запятую; "не нужен: <причина>" - тест проверял мост, счётчик, копию или устройство старого `App`.

## Переехавшие в общие крейты

Чистые тесты этих файлов уехали с кодом; оставшиеся в файле тесты - в таблице ниже.

| файл main | куда |
|---|---|
| crates/pepe/src/app/frame/mod.rs | переехал в pepe-lib |
| crates/pepe/src/chat/chats.rs | переехал в pepe-lib |
| crates/pepe/src/chat/mod.rs | переехал в pepe-lib |
| crates/pepe/src/chrome/popup/menu/actions.rs | переехал в pepe-lib |
| crates/pepe/src/chrome/popup/modal/mod.rs | переехал в pepe-lib |
| crates/pepe/src/chrome/setup/settings_dialog/keys.rs | переехал в pepe-lib |
| crates/pepe/src/config/settings.rs | переехал в pepe-lib |
| crates/pepe/src/editor/commands.rs | переехал в pepe-lib |
| crates/pepe/src/editor/input_field.rs | переехал в pepe-lib |
| crates/pepe/src/editor/jump.rs | переехал в pepe-lib |
| crates/pepe/src/editor/keys/mod.rs | переехал в pepe-lib |
| crates/pepe/src/editor/panes/glide.rs | переехал в pepe-lib |
| crates/pepe/src/editor/scroll.rs | переехал в pepe-lib |
| crates/pepe/src/files/disk/save.rs | переехал в pepe-lib |
| crates/pepe/src/files/file_moves.rs | переехал в pepe-lib |
| crates/pepe/src/files/file_ops/naming.rs | переехал в pepe-lib |
| crates/pepe/src/files/file_undo.rs | переехал в pepe-lib |
| crates/pepe/src/infra/dirs.rs | переехал в pepe-lib |
| crates/pepe/src/infra/guard.rs | переехал в pepe-lib |
| crates/pepe/src/infra/log.rs | переехал в pepe-lib |
| crates/pepe/src/infra/process.rs | переехал в pepe-lib |
| crates/pepe/src/infra/url.rs | переехал в pepe-lib |
| crates/pepe/src/infra/util.rs | переехал в pepe-lib |
| crates/pepe/src/keymap/mod.rs | переехал в pepe-lib |
| crates/pepe/src/keymap/outside.rs | переехал в pepe-lib |
| crates/pepe/src/keymap/pressed.rs | переехал в pepe-lib |
| crates/pepe/src/lang/diag/checks.rs | переехал в pepe-lib |
| crates/pepe/src/lang/diag/fixes.rs | переехал в pepe-lib |
| crates/pepe/src/lang/diag/problems.rs | переехал в pepe-lib |
| crates/pepe/src/lang/hints/completion/mod.rs | переехал в pepe-lib |
| crates/pepe/src/lang/hints/completion/server.rs | переехал в pepe-lib |
| crates/pepe/src/lang/hints/completion/words.rs | переехал в pepe-lib |
| crates/pepe/src/lang/hints/crumbs.rs | переехал в pepe-lib |
| crates/pepe/src/lang/hints/docblock.rs | переехал в pepe-lib |
| crates/pepe/src/lang/hints/hover.rs | переехал в pepe-lib |
| crates/pepe/src/lang/hints/signature.rs | переехал в pepe-lib |
| crates/pepe/src/lang/nav/code_nav/mod.rs | переехал в pepe-lib |
| crates/pepe/src/lang/nav/places.rs | переехал в pepe-lib |
| crates/pepe/src/lang/parse/semantic_tokens.rs | переехал в pepe-lib |
| crates/pepe/src/lang/syntax/mod.rs | переехал в pepe-lib |
| crates/pepe/src/lsp/language_servers/answers.rs | переехал в pepe-lib |
| crates/pepe/src/lsp/language_servers/mod.rs | переехал в pepe-lib |
| crates/pepe/src/lsp/language_servers/questions.rs | переехал в pepe-lib |
| crates/pepe/src/lsp/language_servers/replies.rs | переехал в pepe-lib |
| crates/pepe/src/lsp/language_servers/sync.rs | переехал в pepe-lib |
| crates/pepe/src/lsp/mod.rs | переехал в pepe-lib |
| crates/pepe/src/lsp/registry/install.rs | переехал в pepe-lib |
| crates/pepe/src/lsp/registry/mod.rs | переехал в pepe-lib |
| crates/pepe/src/platform/desktop.rs | переехал в pepe-lib |
| crates/pepe/src/platform/environment.rs | переехал в pepe-lib |
| crates/pepe/src/platform/linux/watch.rs | переехал в pepe-lib |
| crates/pepe/src/search/files.rs | переехал в pepe-lib |
| crates/pepe/src/search/finder.rs | переехал в pepe-lib |
| crates/pepe/src/search/fuzzy.rs | переехал в pepe-lib |
| crates/pepe/src/search/project_search/mod.rs | переехал в pepe-lib |
| crates/pepe/src/search/project_search/replace.rs | переехал в pepe-lib |
| crates/pepe/src/search/project_search/scan.rs | переехал в pepe-lib |
| crates/pepe/src/session/mod.rs | переехал в pepe-lib |
| crates/pepe/src/session/rescue_files.rs | переехал в pepe-lib |
| crates/pepe/src/session/state.rs | переехал в pepe-lib |
| crates/pepe/src/vcs/branch_review.rs | переехал в pepe-lib |
| crates/pepe/src/vcs/git.rs | переехал в pepe-lib |
| crates/pepe/src/vcs/status.rs | переехал в pepe-lib |
| crates/pepe/src/viewers/archive.rs | переехал в pepe-lib |
| crates/pepe/src/viewers/pdf.rs | переехал в pepe-lib |
| crates/pepe/src/viewers/pdf_viewer.rs | переехал в pepe-lib |
| crates/pepe/src/viewers/picture.rs | переехал в pepe-lib |
| crates/pepe/src/viewers/picture_viewer.rs | переехал в pepe-lib |
| crates/pepe/src/viewers/preview.rs | переехал в pepe-lib |
| crates/pepe/src/viewers/preview_images.rs | переехал в pepe-lib |
| crates/pepe/src/viewers/video.rs | переехал в pepe-lib |

## Тесты на `App`

| тест main | в новом |
|---|---|
| app::harness::bench::tests::answer_by_an_unknown_ticket_fails | не нужен: самопроверка обвязки старых тестов (билеты вопросов между компонентами старого App на пробных компонентах) |
| app::harness::bench::tests::asker_dropped_without_the_last_answer_fails | не нужен: самопроверка обвязки старых тестов (билеты вопросов между компонентами старого App на пробных компонентах) |
| app::harness::bench::tests::bridge_is_a_legacy_entry_with_what_it_did_under_it | не нужен: самопроверка обвязки старых тестов (трасса сообщений между компонентами старого App на пробных компонентах Probe/Echo/Tally) |
| app::harness::bench::tests::copies_are_read_from_records_of_their_kind | не нужен: самопроверка обвязки старых тестов (сверка копий текстов между частями старого App) |
| app::harness::bench::tests::deadlines_fire_by_time_then_part_and_redraw_only_ones_leave_no_root | не нужен: самопроверка обвязки старых тестов (трасса сообщений между компонентами старого App на пробных компонентах Probe/Echo/Tally) |
| app::harness::bench::tests::endless_messages_are_cut_and_the_state_is_replayed | не нужен: самопроверка обвязки старых тестов (сброс части старого App и трасса паники на пробных компонентах) |
| app::harness::bench::tests::exit_is_an_entry_and_ends_the_run | не нужен: самопроверка обвязки старых тестов (трасса сообщений между компонентами старого App на пробных компонентах Probe/Echo/Tally) |
| app::harness::bench::tests::fact_children_are_grouped_by_recipient_and_both_orders_agree | не нужен: самопроверка обвязки старых тестов (трасса сообщений между компонентами старого App на пробных компонентах Probe/Echo/Tally) |
| app::harness::bench::tests::frame_goes_the_old_way_and_a_key_through_keymap | не нужен: самопроверка обвязки старых тестов (трасса сообщений между компонентами старого App на пробных компонентах Probe/Echo/Tally) |
| app::harness::bench::tests::holder_that_lost_a_copy_fails | не нужен: самопроверка обвязки старых тестов (сверка копий текстов между частями старого App) |
| app::harness::bench::tests::late_reply_after_the_wait_is_dropped | не нужен: самопроверка обвязки старых тестов (очередь потоков и поздние ответы пробного компонента старого App) |
| app::harness::bench::tests::late_reply_that_changes_state_fails | не нужен: самопроверка обвязки старых тестов (очередь потоков и поздние ответы пробного компонента старого App) |
| app::harness::bench::tests::lost_thread_answers_with_its_lost_message | не нужен: самопроверка обвязки старых тестов (очередь потоков и поздние ответы пробного компонента старого App) |
| app::harness::bench::tests::message_from_the_loop_is_a_root_and_its_effects_are_children_in_order | не нужен: самопроверка обвязки старых тестов (трасса сообщений между компонентами старого App на пробных компонентах Probe/Echo/Tally) |
| app::harness::bench::tests::obligation_kept_after_the_reset_fails | не нужен: самопроверка обвязки старых тестов (билеты вопросов между компонентами старого App на пробных компонентах) |
| app::harness::bench::tests::panic_in_a_bridge_replays_the_state_and_the_stack_goes_on | не нужен: самопроверка обвязки старых тестов (сброс части старого App и трасса паники на пробных компонентах) |
| app::harness::bench::tests::panic_in_a_deadline_is_under_its_root | не нужен: самопроверка обвязки старых тестов (сброс части старого App и трасса паники на пробных компонентах) |
| app::harness::bench::tests::panic_in_a_fact_resets_the_part_before_the_consequences | не нужен: самопроверка обвязки старых тестов (сброс части старого App и трасса паники на пробных компонентах) |
| app::harness::bench::tests::panic_in_a_message_resets_the_part_and_the_rest_of_the_stack_goes_on | не нужен: самопроверка обвязки старых тестов (сброс части старого App и трасса паники на пробных компонентах) |
| app::harness::bench::tests::panic_in_a_variant_never_delivered_fails | не нужен: самопроверка обвязки старых тестов (сброс части старого App и трасса паники на пробных компонентах) |
| app::harness::bench::tests::question_answered_once_leaves_no_ticket | не нужен: самопроверка обвязки старых тестов (билеты вопросов между компонентами старого App на пробных компонентах) |
| app::harness::bench::tests::reset_of_either_side_ends_the_question | не нужен: самопроверка обвязки старых тестов (билеты вопросов между компонентами старого App на пробных компонентах) |
| app::harness::bench::tests::scene_opens_and_edits_files_without_entries_and_copies_are_checked | не нужен: самопроверка обвязки старых тестов (построитель Scene старого App) |
| app::harness::bench::tests::scene_places_a_closed_file_and_checks_the_tools | не нужен: самопроверка обвязки старых тестов (построитель Scene старого App) |
| app::harness::bench::tests::scene_reads_the_session_with_places | не нужен: самопроверка обвязки старых тестов (построитель Scene старого App) |
| app::harness::bench::tests::stale_copy_fails | не нужен: самопроверка обвязки старых тестов (сверка копий текстов между частями старого App) |
| app::harness::bench::tests::summary_orders_maps_and_sets_and_hides_moments | не нужен: самопроверка обвязки старых тестов (сводка состояния старого App для сравнения двух порядков) |
| app::harness::bench::tests::thread_waits_in_the_queue_and_its_reply_is_a_root | не нужен: самопроверка обвязки старых тестов (очередь потоков и поздние ответы пробного компонента старого App) |
| app::harness::bench::tests::trace_with_a_missing_entry_fails | не нужен: самопроверка обвязки старых тестов (трасса сообщений между компонентами старого App на пробных компонентах Probe/Echo/Tally) |
| app::harness::bench::tests::trace_with_an_extra_entry_fails | не нужен: самопроверка обвязки старых тестов (трасса сообщений между компонентами старого App на пробных компонентах Probe/Echo/Tally) |
| app::harness::bench::tests::trace_with_another_order_within_a_handler_fails | не нужен: самопроверка обвязки старых тестов (трасса сообщений между компонентами старого App на пробных компонентах Probe/Echo/Tally) |
| app::harness::bench::tests::two_orders_with_different_summaries_fail | не нужен: самопроверка обвязки старых тестов (сводка состояния старого App для сравнения двух порядков) |
| app::harness::bench::tests::window_effects_are_entries_and_agree_in_both_orders | не нужен: самопроверка обвязки старых тестов (трасса сообщений между компонентами старого App на пробных компонентах Probe/Echo/Tally) |
| app::replay::player::code_size_is_not_shared_with_neighbours | не нужен: изоляция размера кода между потоками соседних тестов - устройство обвязки тестов (code_zoom в pepe_ui свой у потока под cfg(test)), не поведение пользователя |
| app::replay::player::replay | scenarios::replay::replay |
| app::replay::player::replay_is_the_same_twice_and_elsewhere | scenarios::replay::replay_is_the_same_twice_and_elsewhere |
| app::component::tests::answered_thread_sends_no_lost_and_is_joined_on_exit | не нужен: протокол фоновых потоков старого App (ответ Lost, Keep::JoinOnExit, join_threads); в новом работы идут полосами exec, выход после записи - world::scenarios::window_closes_after_the_started_write |
| app::component::tests::due_deadline_fires_once_and_the_next_one_is_returned | не нужен: внутренний планировщик сроков старого App (deadlines() и возврат следующего срока) |
| app::component::tests::effects_keep_their_order_and_tickets_are_new | не нужен: устройство Fx старого (порядок шагов-эффектов, номера билетов, legacy-шаг) |
| app::component::tests::endless_effect_chain_is_cut_as_an_event_panic | scenarios::rules::circle_of_messages_is_cut_and_the_third_is_the_exit, scenarios::rules::circle_cut_on_the_closing_tells_everyone |
| app::component::tests::fallen_thread_answers_its_owner_once_with_lost | world::scenarios::fallen_lane_thread_fails_its_work_only, scenarios::status::sign_goes_out_at_every_end_of_the_work |
| app::component::tests::layers_are_a_set | не нужен: внутренний тип Layers старого App |
| app::component::tests::panic_in_one_component_resets_it_and_leaves_the_others | scenarios::panics::every_owner_survives_a_panic_in_handle, scenarios::panics::texts_keep_the_edit_made_before_the_panic, scenarios::status::failure_leads_to_the_journal |
| app::component::tests::panicking_router_command_resets_only_its_component | scenarios::panics::every_owner_survives_a_panic_in_under, scenarios::panics::panic_in_under_cancels_this_press_only |
| app::component::tests::pending_forgets_tickets_to_the_reset_part | не нужен: структура ожидающих билетов Pending старого; видимое следствие в новом - scenarios::panics::reset_of_the_asker_takes_its_question_off |
| app::component::tests::third_component_panic_in_a_row_sets_the_exit_error | scenarios::panics::third_panic_of_anyone_is_the_exit |
| app::frame::drawn::every_caret_and_selection_is_drawn_and_the_status_counts_carets | texts::paint::tests::selections_and_carets_are_drawn_as_before, scenarios::status::line_counts_carets_and_the_selected, replay/текст-правка.txt |
| app::frame::drawn::file_encoding_is_a_button_in_the_status_line_lit_under_the_pointer | scenarios::status::encoding_is_lit_under_the_pointer, replay/диск-кодировка.txt |
| app::frame::drawn::git::authors_column_leaves_the_cursor_row_plain_and_signs_every_committed_row | scenarios::looks::authors_column_signs_every_committed_row_and_leaves_the_cursor_row_plain, scenarios::vcs::the_authors_column_moves_the_text_and_signs_committed_lines |
| app::frame::drawn::git::names_in_tabs_and_tree_take_the_git_status_color_and_folders_with_changes_are_modified | scenarios::looks::names_take_the_colour_of_their_git_state_in_tabs_and_tree, scenarios::vcs::names_of_tabs_take_the_colour_of_their_state, scenarios::vcs::folders_with_changes_inside_are_painted_in_the_tree |
| app::frame::drawn::git::saving_a_file_asks_git_again_and_its_tab_turns_modified | scenarios::vcs::a_saved_text_asks_git_again |
| app::frame::drawn::interface_signs_are_icons_and_never_glyphs_of_an_icon_font | scenarios::looks::interface_signs_are_icons_and_never_glyphs_of_an_icon_font |
| app::frame::drawn::keys::keys_tab_shows_groups_changed_names_and_taken_chips | scenarios::settings_read::keys_tab_shows_groups_changed_names_and_taken_chips |
| app::frame::drawn::keys::record_surface_shows_the_candidate_the_verdict_and_both_buttons | scenarios::settings_read::record_surface_shows_the_candidate_the_verdict_and_both_buttons, scenarios::setup::recorded_stroke_is_stored_and_reset_all_brings_back_the_defaults |
| app::frame::drawn::known_file_types_have_their_logo_in_tabs_and_tree_and_others_the_plain_file | replay/язык-php.txt, replay/язык-rust.txt, replay/язык-typescript.txt, replay/язык-json.txt, replay/дерево-панель.txt |
| app::frame::drawn::lang::crumbs_stand_below_the_text_and_lead_to_the_start_of_their_part | scenarios::looks::crumb_parts_are_muted_but_the_last_and_a_chevron_stands_between, scenarios::crumbs::press_on_a_part_leads_to_its_start, scenarios::crumbs::strip_stands_while_the_server_gives_the_outline |
| app::frame::drawn::lang::inheritance_signs_are_blue_arrows_at_their_methods_and_interface_ones_stay_green | scenarios::looks::method_signs_are_blue_for_classes_and_green_for_interfaces_with_their_tips, scenarios::nav::method_signs_come_from_the_hierarchy_and_follow_edits |
| app::frame::drawn::lang::signature_tip_stands_above_the_typed_line_with_the_current_parameter_lit | scenarios::hints::signature_comes_by_the_call_sign_and_turns_its_overloads, replay/подсказка-параметры.txt |
| app::frame::drawn::menu::action_menu_rows_take_keys_from_the_keymap_and_grey_what_would_not_work | scenarios::settings_read::rows_of_the_text_menu_take_keys_from_the_settings_file, scenarios::texts::copy_waits_for_the_paste_in_progress |
| app::frame::drawn::need::need_window_names_the_action_and_offers_install_and_cancel | scenarios::need::missing_grammar_of_the_open_text_is_asked_about, scenarios::windows::window_looks_follow_from_the_question, replay/окошки.txt |
| app::frame::drawn::pig_on_the_empty_editor_is_gray_and_takes_its_colors_under_the_pointer | replay/вкладки-пусто.txt |
| app::frame::drawn::rendered_docblock_has_no_darker_backing_a_left_guide_and_a_capped_width | scenarios::looks::rendered_docblock_in_a_wide_window_is_capped_and_has_a_guide_and_no_darker_backing, scenarios::hints::docblock_height_follows_the_width_and_the_code_size |
| app::frame::drawn::screenshot::screenshot | не нужен: ручной инструмент снимка docs/screenshot.png для README (#[ignore]), ничего не проверяет |
| app::frame::drawn::search::click_in_text_takes_the_focus_ring_off_the_search_field_and_ctrl_f_puts_it_back | scenarios::focus::typing_goes_to_the_text_clicked_under_an_open_search_line, replay/поиск-мышью.txt |
| app::frame::drawn::search::project_replace_lists_files_with_checks_and_lines_with_the_swap | replay/поиск-по-проекту.txt, replay/поиск-мышью.txt, scenarios::search::project_replace_edits_open_texts_and_writes_closed_files |
| app::frame::drawn::search::quick_open_row_shows_the_line_it_will_jump_to_after_the_name | scenarios::search::file_is_found_by_its_name_and_opened_at_the_place, replay/поиск-файла-мышью.txt |
| app::frame::drawn::search::search_switches_show_their_state_and_the_replace_row_holds_its_field_and_buttons | replay/поиск-в-тексте.txt, scenarios::search::switches_are_one_for_all_searches_and_a_bad_pattern_is_told |
| app::frame::drawn::tab_and_tree_menus_end_with_the_copy_path_rows_without_keys | replay/вкладки-меню.txt, replay/дерево-панель.txt |
| app::frame::drawn::tabs_of_foreign_files_are_signed_in_the_foreign_tint_and_own_in_the_plain_one | scenarios::looks::tabs_of_foreign_files_are_signed_in_the_foreign_tint_and_own_in_the_plain_one |
| app::frame::drawn::three_tab_rows_fill_in_order_and_the_shown_tab_has_its_sheet_in_any_row | scenarios::tabs::rows_of_tabs_are_three_at_most_and_roll_by_whole_rows, replay/вкладки-ряды.txt |
| app::frame::drawn::tree_grip_lies_on_the_tree_border_also_with_the_right_pane_active | scenarios::looks::tree_grip_lies_on_the_tree_border_also_with_the_right_pane_active, scenarios::pointer::border_of_the_files_panel_is_dragged_within_its_limits |
| app::frame::tests::caret_blinks_only_where_it_is_drawn | scenarios::drawing::caret_and_bar_are_only_where_the_keys_are, replay/настройки-экран.txt |
| app::tests::boundary_skips_a_panicking_event_and_the_third_in_a_row_exits | world::scenarios::third_panic_outside_components_closes_the_window, scenarios::status::failure_leads_to_the_journal |
| chat::chats::tests::lost_chat_thread_ends_the_chat | scenarios::talk::new_chat_starts_after_its_script_is_opened_and_writes_into_it, world::scenarios::chat_process_writes_its_script, scenarios::disk::transcript_of_a_live_chat_is_not_checked |
| chat::chats::tests::new_chat_starts_only_after_its_script_is_opened | scenarios::talk::new_chat_starts_after_its_script_is_opened_and_writes_into_it, scenarios::talk::failed_launch_stops_the_chat |
| chat::chats::tests::no_saved_chats_are_told | scenarios::talk::no_saved_chats_are_told |
| chat::chats::tests::reset_after_panic_talk_stops_its_chats | scenarios::talk::reset_of_talk_puts_chats_out_and_scripts_are_checked_again |
| config::tests::applied_keys_relabel_the_interface | scenarios::settings_read::applied_keys_relabel_the_interface |
| config::tests::changed_server_command_keeps_other_languages | scenarios::servers::other_command_replaces_the_server_and_raises_the_fallen |
| config::tests::code_size_changes_at_once_and_is_stored | scenarios::config::code_size_reset_is_stored_in_the_file, scenarios::pointer::code_size_follows_the_wheel_with_ctrl_and_the_pinch |
| config::tests::lost_write_fails_into_the_status_and_ends_its_work | scenarios::disk::settings_write_fallen_is_a_refusal, scenarios::config::refused_write_is_told, scenarios::status::sign_goes_out_at_every_end_of_the_work |
| config::tests::reset_after_panic_keeps_the_settings_and_rereads_the_file | scenarios::config::reset_after_panic_config_rereads_the_file |
| config::tests::same_settings_text_is_applied_once | scenarios::settings_read::same_settings_text_is_applied_once |
| frame::status::tests::status_tells_messages_by_their_tone_and_work_by_a_short_label | scenarios::status::line_is_drawn_as_before, scenarios::status::message_lives_until_the_next_act, scenarios::status::refused_save_is_told_until_a_save_succeeds, scenarios::servers::first_reading_of_the_project_holds_the_questions_about_it, scenarios::status::the_earliest_work_is_shown |
| guard::tests::delayed_saves_merge_their_files | не нужен: чистая функция слияния очереди отложенных записей старого Guard (в новом записи идут по файлу через полосу записи); видимое - все просьбы записаны - покрыто races::save_asked_while_writing_writes_the_latest_text, rules::both_saved_tabs_close_and_the_edited_one_stays |
| guard::tests::failed_save_is_kept_for_the_status_line_until_a_save_succeeds | scenarios::status::refused_save_is_told_until_a_save_succeeds, scenarios::status::sign_goes_out_at_every_end_of_the_work |
| guard::tests::question_about_saved_texts_is_dismissed | scenarios::rules::question_about_saved_texts_is_taken_off |
| guard::tests::reset_after_panic_on_unsaved_asks_nothing_and_keeps_the_texts | scenarios::panics::reset_of_the_asker_takes_its_question_off, scenarios::panics::every_owner_survives_a_panic_in_handle |
| guard::tests::reset_of_the_disk_ends_the_save_and_starts_the_delayed_one | scenarios::rules::save_asked_again_outlives_the_reset_of_disk, scenarios::review2::s11_save_again_after_disk_fell_while_writing |
| guard::tests::saves_run_one_at_a_time_and_the_delayed_one_follows | scenarios::races::save_asked_while_writing_writes_the_latest_text, scenarios::rules::both_saved_tabs_close_and_the_edited_one_stays, scenarios::rules::typed_during_the_second_write_is_not_written |
| history::tests::history_forgets_oldest_place_past_limit | scenarios::history::history_remembers_a_hundred_places |
| history::tests::renamed_directory_moves_places_in_history | history::tests::places_of_a_moved_folder_lead_to_the_new_one, scenarios::history::places_follow_the_renamed_file |
| history::tests::reset_after_panic_on_left_keeps_the_places | scenarios::history::history_outlives_its_fall |
| history::tests::step_skips_current_place_and_keeps_way_back | history::tests::step_skips_the_place_of_the_caret_and_keeps_the_way_back, scenarios::history::steps_lead_back_and_forward_through_files_and_places |
| infra::answers::tests::answer_to_a_question_asked_before_a_reset_is_shown_but_not_kept | scenarios::hover::answer_given_before_the_reload_is_not_shown_for_the_file_opened_again, scenarios::hover::change_on_disk_outdates_the_answer_and_own_save_does_not |
| infra::answers::tests::answers_over_the_limit_push_out_the_longest_unused | scenarios::settings_read::answers_over_the_limit_push_out_the_longest_unused |
| infra::answers::tests::edit_drops_answers_about_the_file_and_the_project_but_not_about_other_files | scenarios::hover::answers_outlive_our_writes_and_a_foreign_change_takes_only_its_own, scenarios::hover::edit_closed_inside_the_pause_outdates_the_answers, scenarios::hover::second_hover_is_answered_at_once_and_then_by_the_fresh_one |
| infra::answers::tests::repeated_question_is_answered_at_once_and_same_fresh_answer_is_not_shown_again | scenarios::servers::saved_answer_comes_at_once_and_the_fresh_one_only_when_it_differs, scenarios::hover::second_hover_is_answered_at_once_and_then_by_the_fresh_one |
| infra::answers::tests::shared_answer_comes_from_the_cache_first_and_again_only_when_it_changed | scenarios::search::window_opens_with_the_former_list_until_the_disk_changes |
| infra::guard::tests::panic_counter_trips_on_the_third_panic_within_ten_seconds | scenarios::panics::third_panic_of_anyone_is_the_exit, scenarios::panics::second_panic_in_a_row_is_survived |
| infra::work_queue::tests::new_request_makes_the_old_one_stale_for_every_clone | не нужен: счётчик последнего запроса (Latest) рабочих потоков поиска старого; в новом устаревание - слоты полос exec/work.rs, видимое покрыто search::answer_to_the_former_search_is_not_shown |
| infra::work_queue::tests::newest_ask_goes_first_once_per_item | не нужен: порядок очереди рабочего потока страниц PDF старого (newest_first); в новом полосы exec/work.rs, видимое покрыто viewers::pages_gone_from_sight_are_not_drawn |
| infra::work_queue::tests::serve_merges_queued_asks_and_stops_when_closed | не нужен: цикл рабочего потока старого (serve) и его остановка при закрытом цикле событий; в новом работы исполняют полосы exec/work.rs |
| keymap::tests::reset_after_panic_on_key_loses_the_press_and_keeps_the_text | scenarios::panics::every_owner_survives_a_panic_in_input, scenarios::panics::texts_keep_the_edit_made_before_the_panic, scenarios::panics::panic_in_under_cancels_this_press_only |
| keymap::tests::window_modifiers_become_stroke_modifiers | world::scenarios::keys_act_in_any_layout_and_type_only_plain_text, scenarios::pointer::modifiers_change_what_a_press_in_the_text_does |
| keymap::today::tests::keys_today | scenarios::keys_today::archive_today, scenarios::keys_today::carets_today, scenarios::keys_today::completion_today, scenarios::keys_today::editor_today, scenarios::keys_today::files_today, scenarios::keys_today::find_today, scenarios::keys_today::grep_today, scenarios::keys_today::listing_today, scenarios::keys_today::overloads_today, scenarios::keys_today::picture_today, scenarios::keys_today::projects_menu_today, scenarios::keys_today::question_today, scenarios::keys_today::settings_today, scenarios::keys_today::text_menu_today, scenarios::keys_today::tree_today, scenarios::keys_today::welcome_today, scenarios::keys_today::window_today, scenarios::keys_today::every_state_is_checked |
| layout::tests::pulled_border_is_laid_and_the_hidden_panel_comes_back_as_wide | scenarios::pointer::border_of_the_files_panel_is_dragged_within_its_limits, scenarios::tabs::hidden_panel_of_files_leaves_a_rail_and_comes_back_as_wide |
| layout::tests::reset_after_panic_keeps_the_split_and_lays_it_again | scenarios::pointer::border_of_the_files_panel_is_dragged_within_its_limits, scenarios::panics::every_owner_survives_a_panic_in_handle |
| scenarios::c10::tests::colors_of_a_text_closed_after_ctrl_b_are_dropped | scenarios::colors::colours_of_a_closed_text_are_dropped |
| scenarios::c10::tests::panic_on_follow_link_resets_nav_and_copies_agree | scenarios::panics::every_owner_survives_a_panic_in_handle |
| scenarios::c10::tests::trace | не нужен: трасса сообщений между компонентами старого |
| scenarios::c11::tests::colors_of_a_text_closed_after_a_signature_are_dropped | scenarios::colors::colours_of_a_closed_text_are_dropped |
| scenarios::c11::tests::panic_on_answered_resets_nav_and_copies_agree | scenarios::panics::every_owner_survives_a_panic_in_handle, scenarios::hover::answer_to_the_fallen_is_not_delivered |
| scenarios::c11::tests::panic_on_signature_resets_hints_and_copies_agree | scenarios::panics::every_owner_survives_a_panic_in_handle, scenarios::hints::fresh_answer_after_a_fall_is_asked_again |
| scenarios::c11::tests::trace_1 | не нужен: трасса сообщений между компонентами старого |
| scenarios::c11::tests::trace_2 | не нужен: трасса сообщений между компонентами старого |
| scenarios::c11::tests::trace_3 | не нужен: трасса сообщений между компонентами старого |
| scenarios::c11::tests::trace_4 | не нужен: трасса сообщений между компонентами старого |
| scenarios::c12::tests::colors_of_a_text_closed_while_the_list_is_open_are_dropped | scenarios::colors::colours_of_a_closed_text_are_dropped, scenarios::completion::closed_text_takes_the_list |
| scenarios::c12::tests::panic_on_the_completed_answer_resets_hints_and_copies_agree | scenarios::completion::panic_in_the_middle_of_typing_loses_only_the_list |
| scenarios::c12::tests::trace | scenarios::completion::typed_letter_opens_the_list_of_the_server_and_tab_inserts |
| scenarios::c1::tests::fallen_reading_thread_fails_the_opening | scenarios::falls::fallen_reading_opens_nothing |
| scenarios::c1::tests::panic_on_loaded_resets_texts_and_copies_agree | scenarios::panics::file_is_opened_again_after_the_fallen_opening |
| scenarios::c1::tests::panic_on_put_leaves_no_text_without_a_tab | scenarios::panics::tabs_follow_the_texts_wherever_panes_falls |
| scenarios::c1::tests::reply_after_the_peek_left_is_dropped | scenarios::rules::text_opened_for_the_preview_goes_with_it |
| scenarios::c1::tests::trace | не нужен: трасса сообщений между компонентами старого |
| scenarios::c2::tests::panic_on_switch_resets_panes_and_copies_agree | scenarios::panics::tabs_follow_the_texts_wherever_panes_falls |
| scenarios::c2::tests::reply_after_switching_and_refolding_is_dropped | scenarios::files::late_listing_of_a_folded_folder_changes_nothing |
| scenarios::c2::tests::trace_1 | не нужен: трасса сообщений между компонентами старого |
| scenarios::c2::tests::trace_2 | не нужен: трасса сообщений между компонентами старого |
| scenarios::c3::tests::panic_on_close_resets_texts_and_copies_agree | scenarios::disk::section_8_survives_a_panic_of_the_texts, scenarios::rules::tab_stays_when_its_write_was_lost |
| scenarios::c3::tests::reply_after_closing_and_refolding_is_dropped | scenarios::files::late_listing_of_a_folded_folder_changes_nothing |
| scenarios::c3::tests::trace_1 | не нужен: трасса сообщений между компонентами старого |
| scenarios::c3::tests::trace_2 | не нужен: трасса сообщений между компонентами старого |
| scenarios::c4::tests::reset_after_panic_on_written_keeps_the_edits_and_ends_the_save | scenarios::disk_review::panic_of_the_disk_during_the_write_then_save_again, scenarios::rules::save_asked_again_outlives_the_reset_of_disk |
| scenarios::c4::tests::trace | не нужен: трасса сообщений между компонентами старого |
| scenarios::c4::tests::written_after_the_reset_of_the_disk_is_dropped | scenarios::panics::own_write_lost_with_the_reset_is_not_a_foreign_change |
| scenarios::c5::tests::close_during_a_save_exits_after_it | scenarios::races::quit_right_after_the_save_waits_for_it |
| scenarios::c5::tests::close_without_edits_exits_at_once | scenarios::focus::window_button_works_over_an_open_menu, scenarios::drawing::title_buttons_are_pressed_only_where_they_are_drawn |
| scenarios::c5::tests::read_after_the_tab_closed_is_dropped | scenarios::races::taken_from_disk_for_the_former_opening_is_dropped |
| scenarios::c5::tests::reset_after_panic_on_close_keeps_the_window_and_asks_again | scenarios::panics::panic_of_the_popup_is_a_refusal_for_the_asker, scenarios::panics::reset_of_the_asker_takes_its_question_off, scenarios::disk::section_8_survives_a_panic_of_the_guard, scenarios::rules::edits_are_rescued_after_every_panic |
| scenarios::c5::tests::reset_after_panic_on_question_key_keeps_the_question | scenarios::panics::file_taken_from_disk_is_taken_or_asked_about_again, scenarios::panics::disk_questions_outlive_the_reset_of_disk_and_of_popup |
| scenarios::c5::tests::trace_1 | scenarios::focus::save_question_holds_the_keys_and_the_window_button_still_works, scenarios::popup::unsaved_window_names_files_and_saves_the_checked_ones |
| scenarios::c5::tests::trace_2 | scenarios::popup::press_in_a_question_about_a_file_returns_the_choice, scenarios::rules::taking_is_forgotten_when_texts_fall |
| scenarios::c6::tests::changed_picture_is_read_again | scenarios::viewers::changed_picture_is_read_again_by_the_watch_and_on_focus |
| scenarios::c6::tests::check_of_a_closed_text_is_dropped | scenarios::falls::check_of_a_closed_text_is_dropped |
| scenarios::c6::tests::clean_text_is_reloaded | scenarios::hover::file_changed_on_disk_is_reloaded_and_its_old_answer_is_gone, world::scenarios::file_is_edited_saved_and_reread_after_a_foreign_change |
| scenarios::c6::tests::focus_checks_open_texts_and_rereads_the_tree | world::scenarios::focused_window_checks_every_text, scenarios::files::folders_are_read_again_only_when_their_names_could_change |
| scenarios::c6::tests::reset_after_panic_on_changes_checks_everything_on_the_deadline | scenarios::panics::watch_survives_the_reset_and_lost_changes_are_checked |
| scenarios::c6::tests::trace | scenarios::focus::disk_question_holds_the_keys_and_the_edits, scenarios::popup::press_in_a_question_about_a_file_returns_the_choice |
| scenarios::c7::tests::first_listing_after_the_second_is_dropped | scenarios::files::late_listing_of_a_folded_folder_changes_nothing |
| scenarios::c7::tests::panic_on_the_typed_name_closes_the_line_and_starts_nothing | scenarios::falls::fall_on_the_typed_name_closes_the_field_and_starts_nothing |
| scenarios::c7::tests::renamed_open_file_takes_its_tab_and_the_copies_along | scenarios::files::renamed_open_file_keeps_its_tab_and_edits, scenarios::files::renamed_folder_takes_its_tabs_and_open_folders_along |
| scenarios::c7::tests::trace | scenarios::files::renamed_open_file_keeps_its_tab_and_edits, scenarios::files::name_field_makes_files_and_folders_and_shows_refusals, scenarios::status::sign_goes_out_at_every_end_of_the_work |
| scenarios::c8::tests::colors_of_a_closed_text_are_dropped | scenarios::colors::colours_of_a_closed_text_are_dropped |
| scenarios::c8::tests::fallen_highlighting_thread_fails_without_a_new_thread | scenarios::colors::fallen_parse_is_told_and_the_next_edit_is_parsed |
| scenarios::c8::tests::panic_on_apply_resets_texts_and_copies_agree | scenarios::panics::texts_keep_the_edit_made_before_the_panic |
| scenarios::c8::tests::panic_on_edited_resets_parse_and_copies_agree | scenarios::colors::fallen_owner_keeps_the_colours_and_parses_again, scenarios::panics::every_owner_survives_a_panic_in_on |
| scenarios::c8::tests::trace_1 | не нужен: трасса сообщений между компонентами старого |
| scenarios::c8::tests::trace_2 | не нужен: трасса сообщений между компонентами старого |
| scenarios::c9::tests::colors_of_a_text_closed_while_its_server_prepares_are_dropped | scenarios::colors::colours_of_a_closed_text_are_dropped |
| scenarios::c9::tests::panic_on_provided_resets_servers_and_copies_agree | scenarios::panics::servers_reset_stops_the_process_and_opens_the_texts_anew |
| scenarios::c9::tests::trace_1 | не нужен: трасса сообщений между компонентами старого |
| scenarios::c9::tests::trace_2 | не нужен: трасса сообщений между компонентами старого |
| scenarios::c13::tests::checks_of_former_settings_are_dropped | scenarios::diag::checks_of_former_settings_are_dropped |
| scenarios::c13::tests::lost_checks_free_the_queue | scenarios::diag::lost_check_frees_the_queue |
| scenarios::c13::tests::panic_on_diagnosed_resets_diag_and_copies_agree | scenarios::diag::reset_keeps_the_problems_and_the_queue, scenarios::panics::every_owner_survives_a_panic_in_view, scenarios::panics::every_owner_survives_a_panic_in_handle |
| scenarios::c13::tests::trace_1 | не нужен: трасса сообщений старого App (поведение Alt+Enter - в scenarios::diag::alt_enter_asks_the_server_with_its_problems_and_the_chosen_fix_edits_the_text) |
| scenarios::c13::tests::trace_2 | не нужен: трасса сообщений старого App (замечания сервера - в scenarios::diag::problems_of_the_server_are_underlined_marked_and_flag_the_name) |
| scenarios::c13::tests::trace_3 | не нужен: трасса сообщений старого App (своя проверка по затиханию - в scenarios::diag::own_check_runs_when_typing_is_quiet_on_the_copy_of_the_text) |
| scenarios::c14::tests::colors_of_a_text_closed_after_an_edit_are_dropped | scenarios::colors::colours_of_a_closed_text_are_dropped |
| scenarios::c14::tests::panic_on_edited_resets_nav_and_copies_agree | scenarios::panics::every_owner_survives_a_panic_in_on, scenarios::panics::every_owner_survives_a_panic_in_changed |
| scenarios::c14::tests::trace | не нужен: трасса сообщений старого App (знаки иерархии после правки - в scenarios::nav::method_signs_come_from_the_hierarchy_and_follow_edits) |
| scenarios::c15::tests::fallen_search_thread_clears_the_sign | scenarios::search::fallen_or_cut_walk_is_survived, world::scenarios::fallen_lane_thread_fails_its_work_only |
| scenarios::c15::tests::found_after_the_prompt_closed_is_dropped | scenarios::search::answer_to_the_former_search_is_not_shown |
| scenarios::c15::tests::panic_on_found_resets_search_and_copies_agree | scenarios::search::fallen_search_closes_its_line_and_opens_again, scenarios::panics::panic_in_paint_resets_the_owner_and_the_next_frame_is_whole |
| scenarios::c15::tests::trace | не нужен: трасса сообщений старого App (поиск в файле и F3 - в scenarios::search::typed_selects_the_nearest_and_steps_go_in_a_circle) |
| scenarios::c16::tests::fallen_grep_thread_leaves_an_empty_list | scenarios::search::fallen_project_search_leaves_an_empty_list |
| scenarios::c16::tests::found_after_the_window_closed_is_dropped | scenarios::search::answer_to_the_former_project_search_is_dropped_and_its_work_too |
| scenarios::c16::tests::panic_in_search_closes_the_temporary_tab | scenarios::review2::s22_preview_of_the_fallen_search_leaves_no_tab, scenarios::rules::text_opened_for_the_preview_goes_with_it |
| scenarios::c16::tests::panic_on_grep_done_resets_search_and_copies_agree | scenarios::search::fallen_search_closes_its_line_and_opens_again, scenarios::panics::every_owner_survives_a_panic_in_handle |
| scenarios::c16::tests::peek_shows_only_the_file_it_still_points_at | scenarios::rules::text_opened_for_the_preview_goes_with_it |
| scenarios::c16::tests::trace | не нужен: трасса сообщений старого App (поиск по проекту, предпросмотр, цвета кусков - в scenarios::search::found_lines_take_the_colours_of_their_files, scenarios::search::peek_is_the_text_itself) |
| scenarios::c17::tests::listing_answers_its_asker_and_stays_until_closed | scenarios::talk::saved_chats_are_listed_and_opened |
| scenarios::c17::tests::lost_index_ends_the_busy_sign | scenarios::search::fallen_or_cut_walk_is_survived |
| scenarios::c17::tests::own_list_line_closes_the_panel_listing | scenarios::resets::line_with_its_own_list_closes_the_shown_listing, scenarios::talk::saved_chats_are_not_listed_under_a_line_with_its_own_list |
| scenarios::c17::tests::panic_on_ranked_resets_search_and_closes_its_line | scenarios::search::fallen_search_closes_its_line_and_opens_again, scenarios::panics::panic_in_paint_resets_the_owner_and_the_next_frame_is_whole |
| scenarios::c17::tests::ranking_after_the_prompt_closed_is_dropped | scenarios::search::answers_about_files_come_only_to_the_open_line |
| scenarios::c17::tests::reset_of_the_asker_closes_its_listing | scenarios::resets::reset_of_talk_closes_its_listing |
| scenarios::c17::tests::trace | не нужен: трасса сообщений старого App (поиск файла и открытие Enter - в scenarios::search::file_is_found_by_its_name_and_opened_at_the_place) |
| scenarios::c18::tests::authors_of_an_older_question_are_dropped | scenarios::vcs::authors_of_an_earlier_revision_are_moved_to_the_text, scenarios::vcs::the_authors_column_moves_the_text_and_signs_committed_lines |
| scenarios::c18::tests::panic_on_the_authors_asks_them_again_and_copies_agree | scenarios::resets::panic_on_the_authors_asks_them_again |
| scenarios::c18::tests::trace_1 | не нужен: трасса сообщений старого App (авторы показанного текста - в scenarios::vcs::the_cursor_line_is_signed_with_its_author) |
| scenarios::c18::tests::trace_2 | не нужен: трасса сообщений старого App (переход на ветку - в scenarios::branches::checkout_lists_local_branches_and_switches_the_project) |
| scenarios::c19::tests::listing_of_the_previous_project_is_dropped | scenarios::resets::listing_of_the_former_project_is_dropped, scenarios::resets::listing_of_the_former_inner_root_is_dropped |
| scenarios::c19::tests::panic_on_open_project_keeps_the_project_and_copies_agree | scenarios::session::panic_of_the_guard_keeps_the_project, scenarios::panics::every_owner_survives_a_panic_in_handle, scenarios::panics::every_owner_survives_a_panic_in_changed |
| scenarios::c19::tests::trace | не нужен: трасса сообщений старого App (смена проекта меню - в scenarios::session::project_menu_opens_a_recent_project_and_forgets_one) |
| scenarios::c20::tests::lost_session_read_reads_an_empty_session | scenarios::session::fallen_read_of_the_session_reads_an_empty_one |
| scenarios::c20::tests::panic_on_keep_writes_the_window_without_the_session | scenarios::session::panic_while_the_session_is_kept_does_not_count_it_written, scenarios::session::panic_while_the_session_is_kept_writes_it_on_the_next_deadline, scenarios::session::window_that_changed_only_its_size_is_kept_and_survives_a_crash |
| scenarios::c20::tests::session_of_the_previous_root_is_dropped | scenarios::session::session_of_the_previous_root_read_late_is_dropped |
| scenarios::c20::tests::trace_1 | scenarios::session::session_is_written_on_its_deadline_after_an_action |
| scenarios::c20::tests::trace_2 | scenarios::session::shown_file_of_the_session_is_read_first, scenarios::session::written_session_is_read_back_the_same |
| scenarios::c20::tests::trace_3 | scenarios::session::rescued_text_is_asked_about_and_restored |
| scenarios::c21::tests::panic_on_written_keeps_the_settings_and_copies_agree | scenarios::config::reset_after_panic_config_rereads_the_file, scenarios::panics::every_owner_survives_a_panic_in_handle |
| scenarios::c21::tests::reread_overtaken_by_a_write_is_dropped | scenarios::resets::reread_overtaken_by_a_write_is_dropped, scenarios::config::reset_after_panic_config_rereads_the_file |
| scenarios::c21::tests::trace_1 | не нужен: трасса сообщений старого App (открытие экрана и строки - в scenarios::setup::settings_open_and_close_every_way, scenarios::setup::keys_pick_rows_sections_and_edits_are_refused) |
| scenarios::c21::tests::trace_2 | не нужен: трасса сообщений старого App (значение в файл и применение - в scenarios::setup::chosen_value_is_stored_and_applied) |
| scenarios::c21::tests::trace_3 | scenarios::config::settings_tab_is_applied_when_written_and_reread |
| scenarios::c21::tests::trace_4 | не нужен: трасса сообщений старого App (отчёт о подключениях - в scenarios::setup::connections_report_lights_its_sign) |
| scenarios::c22::tests::collision_offers_replace_and_writes_both_lines | scenarios::keys_tab::collision_offers_replace_and_writes_both_lines, scenarios::setup::search_by_press_and_collision_take_the_stroke_away |
| scenarios::c22::tests::keys_layer_takes_the_field_keys | scenarios::keys_tab::search_field_takes_its_keys_and_alt_1_keeps_the_tab |
| scenarios::c22::tests::paste_after_the_asker_reset_is_dropped | scenarios::setup::reset_after_panic_setup_closes_the_screen |
| scenarios::c22::tests::paste_goes_into_the_search_field | scenarios::keys_tab::paste_goes_into_the_search_field |
| scenarios::c22::tests::recording_writes_the_stroke_and_does_not_run_it | replay/настройки-клавиши.txt, scenarios::setup::recorded_stroke_is_stored_and_reset_all_brings_back_the_defaults, scenarios::review3::recording_takes_strokes_instead_of_acts |
| scenarios::c22::tests::reset_of_setup_takes_its_question_down | scenarios::panics::reset_of_the_asker_takes_its_question_off, scenarios::setup::reset_after_panic_setup_closes_the_screen |
| scenarios::c22::tests::reset_removes_the_line_and_reset_all_asks_first | scenarios::keys_tab::reset_of_a_line_and_the_chip_cross_are_stored_at_once, scenarios::setup::recorded_stroke_is_stored_and_reset_all_brings_back_the_defaults |
| scenarios::c22::tests::search_by_press_finds_the_act_and_toggles_off | scenarios::keys_tab::search_by_press_finds_the_last_stroke_and_toggles_off, scenarios::setup::search_by_press_and_collision_take_the_stroke_away |
| scenarios::c22::tests::tab_switches_sections_and_other_keys_go_their_way | scenarios::keys_tab::tab_switches_sections_and_down_picks_the_next_line |
| scenarios::c22::tests::trace_1 | scenarios::setup::search_by_press_and_collision_take_the_stroke_away, replay/настройки-клавиши.txt |
| scenarios::c22::tests::trace_2 | scenarios::setup::recorded_stroke_is_stored_and_reset_all_brings_back_the_defaults, replay/настройки-клавиши.txt |
| scenarios::c23::tests::panic_on_the_answer_resets_need_and_copies_agree | scenarios::need::reset_keeps_what_was_decided, scenarios::panics::every_owner_survives_a_panic_in_handle |
| scenarios::c23::tests::survey_answered_after_the_reset_is_dropped | scenarios::resets::survey_answered_after_the_reset_of_need_is_dropped |
| scenarios::c23::tests::trace_1 | не нужен: трасса сообщений старого App (окошко нехватки сервера и установка - в scenarios::need::allowed_server_is_installed_and_started) |
| scenarios::c23::tests::trace_2 | не нужен: трасса сообщений старого App ("Проверить снова" - в scenarios::setup::environment_rows_come_from_the_need, scenarios::need::question_waits_for_the_survey) |
| scenarios::c24::tests::colors_of_a_text_closed_under_its_menu_are_dropped | scenarios::colors::colours_of_a_closed_text_are_dropped |
| scenarios::c24::tests::panic_on_tab_menu_resets_panes_and_copies_agree | scenarios::panics::tabs_follow_the_texts_wherever_panes_falls, scenarios::panics::every_owner_survives_a_panic_in_input |
| scenarios::c24::tests::trace_1 | не нужен: трасса сообщений старого App (меню вкладки - в scenarios::tabs::menu_of_a_tab_acts_on_that_tab) |
| scenarios::c24::tests::trace_2 | не нужен: трасса сообщений старого App (меню текста - в replay/текст-меню.txt) |
| scenarios::c25::tests::colors_of_a_text_dropped_in_the_question_are_dropped | scenarios::colors::colours_of_a_closed_text_are_dropped, scenarios::focus::answer_dont_save_closes_the_tab_without_writing |
| scenarios::c25::tests::panic_on_modal_key_resets_popup_and_copies_agree | scenarios::panics::panic_of_the_popup_is_a_refusal_for_the_asker, scenarios::panics::every_owner_survives_a_panic_in_input |
| scenarios::c25::tests::trace | scenarios::files::trash_asks_and_takes_the_clean_tabs_away |
| scenarios::c26::tests::colors_of_a_text_closed_after_a_key_are_dropped | scenarios::colors::colours_of_a_closed_text_are_dropped |
| scenarios::c26::tests::panic_on_key_resets_keymap_and_copies_agree | scenarios::panics::texts_keep_the_edit_made_before_the_panic, scenarios::panics::every_owner_survives_a_panic_in_input |
| scenarios::c26::tests::trace_1 | не нужен: только трасса сообщений Цикл -> Keymap -> Texts старого, видимых проверок нет (набор буквы проверяет почти каждый сценарий нового) |
| scenarios::c26::tests::trace_2 | scenarios::search::project_is_searched_once_after_a_pause |
| scenarios::c27::tests::listing_stale_after_a_press_in_the_text_is_dropped | scenarios::files::late_listing_of_a_folded_folder_changes_nothing |
| scenarios::c27::tests::panic_on_press_resets_texts_and_copies_agree | scenarios::panics::panic_in_under_cancels_this_press_only, scenarios::panics::every_owner_survives_a_panic_in_input |
| scenarios::c27::tests::press_in_the_text_of_the_other_pane_places_the_caret_at_once | scenarios::jumps::press_in_the_text_of_the_other_pane_places_the_caret_at_once |
| scenarios::c27::tests::pull_beyond_the_bottom_scrolls_and_selects_along | scenarios::pointer::text_rolls_to_the_pointer_beyond_its_edge |
| scenarios::c27::tests::pull_in_the_text_selects_up_to_the_pointer | scenarios::pointer::selection_is_dragged_until_the_button_is_up |
| scenarios::c27::tests::third_press_in_one_place_selects_the_line | scenarios::pointer::clicks_in_one_place_select_the_word_then_the_line |
| scenarios::c27::tests::thumb_follows_the_pointer_and_is_dropped_on_release | scenarios::pointer::thumb_is_dragged_and_the_bar_stays_under_the_pointer |
| scenarios::c27::tests::trace_1 | scenarios::pointer::selection_is_dragged_until_the_button_is_up |
| scenarios::c27::tests::trace_2 | scenarios::files::chosen_row_stays_in_sight_and_the_wheel_is_stopped_by_a_key |
| scenarios::c28::tests::highlight_of_a_carried_and_closed_tab_is_dropped | scenarios::colors::colours_of_a_closed_text_are_dropped, scenarios::tabs::keys_move_tabs_between_the_panels |
| scenarios::c28::tests::panic_on_tab_drag_resets_panes_and_copies_agree | scenarios::panics::every_owner_survives_a_panic_in_input, scenarios::panics::tabs_follow_the_texts_wherever_panes_falls, scenarios::pointer::drag_ends_with_the_fall_of_its_owner |
| scenarios::c28::tests::trace_1 | scenarios::tabs::neighbours_make_room_and_the_dropped_tab_takes_it |
| scenarios::c28::tests::trace_2 | scenarios::pointer::border_of_the_files_panel_is_dragged_within_its_limits |
| scenarios::c29::tests::panic_on_listed_resets_files_and_copies_agree | scenarios::files::fallen_tree_keeps_its_rows_and_drops_what_it_carried, scenarios::panics::every_owner_survives_a_panic_in_handle |
| scenarios::c29::tests::reply_to_a_folded_and_reread_folder_is_dropped | scenarios::files::late_listing_of_a_folded_folder_changes_nothing |
| scenarios::c29::tests::trace_1 | scenarios::files::click_unfolds_a_folder_and_opens_a_file |
| scenarios::c29::tests::trace_2 | scenarios::files::click_unfolds_a_folder_and_opens_a_file |
| scenarios::c30::tests::frame_of_a_closed_video_is_dropped | scenarios::falls::frame_of_a_closed_video_is_dropped |
| scenarios::c30::tests::listing_of_a_closed_archive_is_dropped | scenarios::viewers::view_follows_a_rename_and_is_forgotten_with_its_tab, scenarios::viewers::closed_pdf_drops_late_pages, scenarios::viewers::closed_archive_is_not_unpacked |
| scenarios::c30::tests::panic_on_act_resets_viewers_and_copies_agree | scenarios::viewers::reset_reads_the_views_again, scenarios::panics::every_owner_survives_a_panic_in_input |
| scenarios::c30::tests::trace_1 | не нужен: только трасса одного сообщения Mouse -> Viewers "Wheel" от обвязки старого, видимого итога тест не проверяет |
| scenarios::c30::tests::trace_2 | scenarios::viewers::archive_lists_its_files_and_a_7z_asks_for_its_program, scenarios::need::question_waits_for_the_survey |
| scenarios::c30::tests::trace_3 | scenarios::viewers::video_without_ffmpeg_asks_for_it_and_reads_again_once_installed |
| scenarios::c31::tests::chat_of_a_closed_script_is_dropped | scenarios::talk::closed_script_puts_its_chat_out |
| scenarios::c31::tests::panic_on_update_resets_talk_and_copies_agree | scenarios::talk::reset_of_talk_puts_chats_out_and_scripts_are_checked_again |
| scenarios::c31::tests::trace | scenarios::talk::new_chat_starts_after_its_script_is_opened_and_writes_into_it |
| scenarios::c32::tests::log_read_after_texts_reset_is_dropped | scenarios::falls::reading_finished_after_texts_fell_is_dropped |
| scenarios::c32::tests::panic_on_begin_resets_busy_and_copies_agree | scenarios::status::failure_leads_to_the_journal, scenarios::panics::every_owner_survives_a_panic_in_on |
| scenarios::c32::tests::trace_1 | scenarios::status::failure_leads_to_the_journal |
| scenarios::c32::tests::trace_2 | scenarios::tabs::second_press_closes_the_menu_and_another_tab_opens_its_own |
| scenarios::c33::tests::panic_on_got_forgets_the_paste | scenarios::texts::fallen_paste_keeps_the_text_and_the_next_one_lands |
| scenarios::c33::tests::paste_after_the_asker_reset_is_dropped | scenarios::texts::paste_asked_before_a_fall_is_forgotten, scenarios::texts::fallen_paste_keeps_the_text_and_the_next_one_lands |
| scenarios::c33::tests::trace_1 | scenarios::texts::two_pastes_in_a_row_both_land |
| scenarios::c33::tests::trace_2 | scenarios::texts::copy_waits_for_the_paste_in_progress |
| scenarios::c34::tests::colors_of_a_text_closed_after_a_step_back_are_dropped | scenarios::colors::colours_of_a_closed_text_are_dropped, scenarios::history::steps_lead_back_and_forward_through_files_and_places |
| scenarios::c34::tests::panic_on_step_keeps_the_way_and_copies_agree | scenarios::history::history_outlives_its_fall |
| scenarios::c34::tests::trace | scenarios::history::steps_lead_back_and_forward_through_files_and_places |
| scenarios::c35::tests::highlight_of_a_closed_wrapped_text_is_dropped | scenarios::colors::colours_of_a_closed_text_are_dropped, scenarios::texts::wrap_is_switched_for_the_text_and_goes_by_its_place |
| scenarios::c35::tests::panic_on_wrap_keeps_the_wrap_and_copies_agree | scenarios::texts::switched_wrap_outlives_the_tab_the_rename_and_a_fall |
| scenarios::c35::tests::trace_1 | scenarios::texts::wrap_is_switched_for_the_text_and_goes_by_its_place |
| scenarios::c35::tests::trace_2 | scenarios::pointer::code_size_follows_the_wheel_with_ctrl_and_the_pinch, scenarios::config::code_size_reset_is_stored_in_the_file |
| chrome::busy::tests::reset_after_panic_on_begin_keeps_the_works | scenarios::status::activity_of_a_fallen_owner_is_gone, scenarios::status::sign_goes_out_at_every_end_of_the_work |
| chrome::busy::tests::works_end_only_by_their_own_customer | scenarios::status::the_earliest_work_is_shown, scenarios::status::sign_goes_out_at_every_end_of_the_work |
| chrome::need::tests::action_repeats_by_itself_after_install | scenarios::menus::unpacking_repeats_by_itself_after_install |
| chrome::need::tests::missing_program_asks_at_the_action_and_cancel_keeps_quiet_until_restart | scenarios::need::refusal_is_about_the_action, scenarios::viewers::archive_lists_its_files_and_a_7z_asks_for_its_program, replay/просмотр-архив-без-программы.txt |
| chrome::need::tests::missing_server_asks_before_installing_and_cancel_leaves_the_language_without_it | scenarios::need::missing_server_is_asked_about_and_the_refusal_is_remembered, scenarios::need::question_waits_for_the_survey |
| chrome::need::tests::reset_after_panic_on_the_answer_keeps_the_survey_and_copies_agree | scenarios::need::reset_keeps_what_was_decided |
| chrome::need::tests::without_pkexec_the_window_tells_to_run_the_copied_command | scenarios::need::command_for_the_terminal_is_copied_and_told, scenarios::windows::window_looks_follow_from_the_question |
| chrome::need::view::tests::environment_section_sums_up_and_copies_by_click | scenarios::menus::environment_section_sums_up_what_is_missing, scenarios::need::row_of_the_environment_is_copied |
| chrome::notice::tests::reset_after_panic_on_fail_shows_the_failure | scenarios::status::failure_leads_to_the_journal, scenarios::status::activity_of_a_fallen_owner_is_gone |
| chrome::popup::menu::actions::tests::tab_and_tree_menus_copy_the_path_its_root_form_and_the_name | scenarios::menus::tab_and_tree_menus_copy_the_path_its_root_form_and_the_name |
| chrome::popup::menu::keys::tests::typing_filters_rows_and_escape_closes | scenarios::popup::typing_narrows_the_menu_and_esc_closes_it, scenarios::popup::delete_closes_a_menu_without_forget |
| chrome::popup::menu::places::tests::hidden_usage_kinds_leave_the_list_and_typing_filters_the_rest | scenarios::popup::places_are_filtered_by_kind_with_digits_and_buttons, scenarios::nav::own_definition_asks_for_usages_and_hidden_kinds_are_remembered, replay/меню-с-данными.txt |
| chrome::popup::menu::places::tests::place_line_inside_a_block_comment_is_colored_as_a_comment_of_its_file | scenarios::menus::place_line_inside_a_block_comment_is_colored_as_a_comment_of_its_file |
| chrome::popup::menu::tests::typed_letters_filter_rows_and_mark_matches | scenarios::popup::typing_narrows_the_menu_and_esc_closes_it, replay/меню-с-данными.txt |
| chrome::popup::modal::tests::unsaved_buttons_follow_the_checks | scenarios::popup::unsaved_window_names_files_and_saves_the_checked_ones, scenarios::focus::answer_dont_save_closes_the_tab_without_writing, replay/окошко.txt |
| chrome::popup::tests::action_row_and_its_keys_do_the_same | scenarios::focus::menu_row_does_the_same_as_its_key, scenarios::texts::menu_of_the_text_goes_by_its_state, scenarios::keys_today::editor_today |
| chrome::popup::tests::head_drag_moves_the_dialog_and_double_press_brings_it_back | scenarios::popup::head_drag_moves_the_window_within_the_edges_until_it_closes |
| chrome::popup::tests::need_question_during_the_unsaved_question_does_not_lose_it | scenarios::popup::window_of_another_asker_waits_and_of_the_same_replaces, scenarios::need::questions_are_shown_one_by_one |
| chrome::popup::tests::reset_after_panic_popup_drops_the_menu_and_the_next_one_opens | scenarios::panics::panic_of_the_popup_is_a_refusal_for_the_asker, scenarios::panics::every_owner_survives_a_panic_in_handle |
| chrome::popup::tests::second_question_dismisses_the_first | scenarios::popup::window_of_another_asker_waits_and_of_the_same_replaces |
| chrome::setup::connections::tests::closing_the_setup_stores_the_typed_gitlab | scenarios::setup::typed_gitlab_is_stored_on_esc_close_and_project_change |
| chrome::setup::connections::tests::reset_after_panic_setup_on_connections_closes_the_screen_and_drops_the_work | scenarios::setup::reset_after_panic_setup_closes_the_screen |
| chrome::setup::setting_change::tests::switches_flip_and_themes_step_round | setup::rows::tests::switches_flip_and_themes_step_round |
| chrome::setup::settings_dialog::rows::tests::script_is_the_first_word_with_a_script_extension | setup::rows::tests::script_is_the_first_word_with_a_script_extension |
| chrome::setup::settings_dialog::tests::settings_modal_closes_every_way | scenarios::menus::settings_button_of_the_footer_opens_and_closes_the_screen, scenarios::setup::settings_open_and_close_every_way |
| chrome::setup::toggle_buttons::tests::opener_is_remembered_and_forgotten_with_what_it_opened | scenarios::menus::settings_button_of_the_footer_opens_and_closes_the_screen |
| chrome::setup::toggle_buttons::tests::second_right_click_closes_the_menu_everywhere | scenarios::tabs::second_press_closes_the_menu_and_another_tab_opens_its_own, scenarios::focus::second_right_press_in_the_text_closes_its_menu_wherever_it_lands |
| chrome::setup::toggle_buttons::tests::the_same_button_closes_what_it_opened | scenarios::focus::menu_closes_by_its_own_button_and_by_a_press_outside, scenarios::branches::the_branch_button_opens_and_closes_the_branches, scenarios::pointer::button_never_closes_what_another_opened |
| editor::blink::tests::next_frame_is_due_at_the_phase_change_only_where_the_caret_is_drawn | scenarios::drawing::caret_blinks_only_in_a_focused_window, scenarios::drawing::caret_and_bar_are_only_where_the_keys_are |
| editor::blink::tests::reset_after_panic_on_shown_keeps_the_focus | не нужен: отдельного компонента мигания Blink со своим сбросом в новом нет (мигание - часть Texts), сброс Blink и сверка копий - устройство старого App |
| editor::board::tests::reset_after_panic_on_got_forgets_the_paste_and_keeps_the_buffer | scenarios::texts::fallen_paste_keeps_the_text_and_the_next_one_lands, scenarios::texts::paste_asked_before_a_fall_is_forgotten |
| editor::jump::tests::any_opening_forgets_the_unfinished_jump | scenarios::jumps::any_opening_forgets_the_unfinished_jump |
| editor::jump::tests::changed_line_hop_is_a_jump_back_and_forth | scenarios::jumps::changed_line_hop_is_a_jump_back_and_forth |
| editor::jump::tests::resumed_session_is_not_traced | replay/вкладки-история.txt |
| editor::jump::tests::resumed_tabs_keep_the_session_order | scenarios::session::shown_file_of_the_session_is_read_first, scenarios::session::session_written_by_main_is_read |
| editor::jump::tests::travel_to_closed_file_and_back | scenarios::history::closed_file_of_the_history_is_read_again |
| editor::keys::carets::tests::caret_keys_follow_the_physical_j_and_the_arrows | scenarios::texts::every_edit_key_acts_at_every_caret, scenarios::keys_today::editor_today, scenarios::keys_today::carets_today, world::scenarios::keys_act_in_any_layout_and_type_only_plain_text |
| editor::keys::tests::ctrl_letters_edit_an_ordinary_php_tab | scenarios::keys_today::editor_today, scenarios::keys_today::completion_today |
| editor::keys::tests::ctrl_letters_go_by_the_key_place_on_the_russian_layout | world::scenarios::keys_act_in_any_layout_and_type_only_plain_text |
| editor::keys::tests::hidden_tab_is_not_edited_under_setup | scenarios::setup::keys_pick_rows_sections_and_edits_are_refused, scenarios::setup::keys_under_the_screen_go_as_in_main, scenarios::keys_today::settings_today |
| editor::keys::tests::keys_go_to_the_text_under_an_open_search_and_ctrl_f_returns_them | scenarios::focus::typing_goes_to_the_text_clicked_under_an_open_search_line, scenarios::focus::f3_goes_through_the_found_from_the_text_and_from_the_line, scenarios::focus::esc_in_the_text_closes_the_open_search_line, scenarios::search::edit_of_the_text_searches_again_and_leaves_the_selection, scenarios::search::selected_word_is_searched_and_the_former_text_stays_without_it |
| editor::keys::tests::refused_ctrl_edit_says_why | scenarios::pointer::edit_under_a_screen_with_keys_is_refused_in_its_words, scenarios::pointer::edit_while_a_file_opens_is_refused |
| editor::panes::glide::tests::drag_starts_past_the_threshold_and_follows_the_pointer | scenarios::tabs::neighbours_make_room_and_the_dropped_tab_takes_it, scenarios::pointer::carried_thing_starts_beyond_the_threshold_and_is_cancelled |
| editor::panes::glide::tests::ghost_follows_its_tab_through_a_rearrangement | не нужен: номер призрака и сдвиги соседей в общем ряде старого Panes; в новом призрак привязан к пути файла (следование за переименованным - scenarios::tabs::drag_follows_the_renamed_file_and_ends_with_the_closed_one) |
| editor::panes::glide::tests::only_a_moving_drag_drops_and_split_goes_to_the_end_of_the_right_pane | scenarios::tabs::neighbours_make_room_and_the_dropped_tab_takes_it, scenarios::tabs::tab_dropped_on_the_right_half_opens_a_panel, panes::sides::tests::dropped_tab_takes_the_slot_under_the_pointer |
| editor::panes::sides::tests::carried_tab_goes_to_the_end_of_the_other_pane_and_takes_the_keys | panes::sides::tests::carried_tab_goes_where_it_is_told_and_the_rest_stay_on_the_other_side, panes::sides::tests::single_tab_has_no_neighbour_panel, scenarios::tabs::keys_move_tabs_between_the_panels |
| editor::panes::sides::tests::closing_keeps_each_pane_its_shown_tab_and_the_last_tab_closes_the_pane | panes::sides::tests::closed_tab_gives_way_to_the_next_one_and_an_empty_panel_is_closed, scenarios::tabs::press_shows_the_tab_and_its_cross_closes_it |
| editor::panes::sides::tests::dropped_tab_takes_its_slot_in_its_own_or_the_other_pane | panes::sides::tests::dropped_tab_takes_the_slot_under_the_pointer, scenarios::tabs::neighbours_make_room_and_the_dropped_tab_takes_it, scenarios::tabs::tab_dropped_on_the_right_half_opens_a_panel |
| editor::panes::sides::tests::focus_moves_to_the_pane_of_the_shown_tab_and_the_left_one_keeps_its_tab | scenarios::tabs::press_shows_the_tab_and_its_cross_closes_it, panes::sides::tests::aside_is_the_neighbour_of_the_active_panel |
| editor::panes::sides::tests::opened_tab_takes_its_pane_and_shifts_the_shown_ones | panes::sides::tests::aside_is_the_neighbour_of_the_active_panel, panes::sides::tests::single_tab_has_no_neighbour_panel |
| editor::panes::sides::tests::panes_take_their_spans_of_the_common_row | не нужен: разбиение общего ряда вкладок старого Panes на отрезки панелей (cut); в новом у каждой панели свой ряд |
| editor::panes::tests::any_tab_switch_gives_the_keys_to_the_editor | scenarios::focus::panel_chosen_from_the_tree_takes_the_keys_at_once, scenarios::tabs::press_shows_the_tab_and_its_cross_closes_it |
| editor::panes::tests::dropped_tabs_go_without_a_question_and_the_rest_stay_shown | scenarios::focus::answer_dont_save_closes_the_tab_without_writing, scenarios::tabs::press_shows_the_tab_and_its_cross_closes_it |
| editor::panes::tests::every_tab_move_leaves_the_ghost_with_its_tab_and_the_panes_in_one_state | scenarios::tabs::tab_dropped_on_the_right_half_opens_a_panel, scenarios::tabs::keys_move_tabs_between_the_panels, scenarios::tabs::rolled_rows_stay_when_the_tab_goes_to_the_other_panel |
| editor::panes::tests::focusing_a_pane_keeps_every_pane_its_tabs_rows_and_shown_tab | scenarios::tabs::keys_move_tabs_between_the_panels, panes::sides::tests::rows_stay_scrolled_with_their_panel, scenarios::tabs::wheel_over_the_other_strip_leaves_the_own_rows |
| editor::panes::tests::reset_after_panic_on_close_keeps_the_tabs_and_their_texts | scenarios::panics::tabs_follow_the_texts_wherever_panes_falls |
| editor::panes::tests::session_tabs_return_to_their_panes_and_carried_tabs_close_their_pane | scenarios::session::session_written_by_main_is_read, panes::sides::tests::cycle_goes_round_its_own_panel, panes::sides::tests::closed_tab_gives_way_to_the_next_one_and_an_empty_panel_is_closed, scenarios::tabs::keys_move_tabs_between_the_panels |
| editor::pointer::tests::clicks_count_presses_in_one_place_within_the_pause | scenarios::pointer::clicks_in_one_place_select_the_word_then_the_line, scenarios::pointer::clicks_are_counted_anew_after_a_pause_a_move_and_a_key |
| editor::pointer::tests::press_and_pull_in_the_find_field_select_up_to_the_pointer | widget::field::tests::pointer_places_selects_and_drags, scenarios::focus::search_line_is_edited_as_a_field |
| editor::pointer::tests::reset_after_panic_on_press_forgets_presses_and_keeps_the_text | scenarios::panics::panic_in_under_cancels_this_press_only, scenarios::pointer::press_after_a_lost_release_starts_anew |
| editor::pointer::wheel::tests::wheel_over_the_other_pane_scrolls_it_and_keeps_keys_in_place | scenarios::jumps::wheel_over_the_other_pane_then_over_its_own_stops_the_other, scenarios::pointer::wheel_over_the_other_side_rolls_it_and_keeps_the_keys |
| editor::tabs::tests::session_tabs_take_their_places_whatever_order_they_are_read_in | scenarios::session::shown_file_of_the_session_is_read_first, scenarios::session::session_written_by_main_is_read |
| editor::texts::clip::tests::busy_clipboard_neither_copies_nor_cuts | scenarios::texts::copy_waits_for_the_paste_in_progress |
| editor::texts::clip::tests::cut_line_is_pasted_above_and_copied_line_stays_selected | scenarios::texts::copied_line_is_selected_and_pasted_above_until_another_copy, scenarios::texts::lines_of_every_caret_are_cut_and_pasted_back_one_per_caret |
| editor::texts::clip::tests::lines_of_every_caret_are_cut_and_pasted_back_one_per_caret | scenarios::texts::lines_of_every_caret_are_cut_and_pasted_back_one_per_caret |
| editor::texts::clip::tests::paste_after_an_edit_is_dropped | scenarios::texts::paste_after_the_place_changed_is_dropped |
| editor::texts::tests::held_text_refuses_an_outside_edit_with_a_reason | scenarios::pointer::edit_under_a_question_about_the_file_is_refused, scenarios::search::refused_replace_says_nothing_and_moves_nothing |
| editor::texts::tests::reset_after_panic_on_close_keeps_the_texts_and_their_tabs | scenarios::falls::fall_on_closing_keeps_the_texts_and_their_tabs |
| editor::texts::wrap::tests::alt_z_toggles_the_wrap_of_the_shown_text_laid_on_the_frame | scenarios::texts::wrap_is_switched_for_the_text_and_goes_by_its_place, scenarios::focus::menu_row_does_the_same_as_its_key |
| files::disk::changes::tests::changed_file_is_reloaded_asked_rechecked_or_reported_once | scenarios::file_moves::changed_file_that_is_not_read_is_told_once_or_asked_about_with_edits, scenarios::rules::check_of_the_former_text_is_repeated |
| files::disk::changes::tests::disk_events_are_sorted_by_who_changed_what | scenarios::disk::copies_of_the_checks_are_not_changes, scenarios::typing::saving_clears_the_mark_and_keeps_the_content_name, scenarios::files::change_below_the_root_is_noticed_at_once, scenarios::vcs::a_change_inside_git_asks_the_states_again |
| files::disk::changes::tests::every_button_of_a_disk_question_does_what_it_says | scenarios::file_moves::disk_question_tells_of_unsaved_edits_only_when_there_are_some, scenarios::rules::question_about_the_deleted_file_without_edits_has_one_choice |
| files::disk::changes::tests::unreadable_file_is_not_gone | scenarios::acceptance::p03_unreachable_file_is_not_deleted, world::scenarios::closed_directory_is_not_a_deleted_file, scenarios::rules::file_gone_before_the_reading_is_gone, scenarios::rules::question_about_the_deleted_file_without_edits_has_one_choice |
| files::disk::encodings::tests::reread_asks_about_edits_and_takes_the_file_in_the_chosen_encoding | scenarios::disk::reread_asks_about_edits_and_takes_the_file_in_the_chosen_encoding |
| files::disk::encodings::tests::sign_outside_the_encoding_asks_and_utf8_saves_it | scenarios::disk::sign_outside_the_encoding_asks_and_utf8_saves_it |
| files::disk::work::tests::lost_write_fails_every_file_and_ends_the_save | scenarios::status::sign_goes_out_at_every_end_of_the_work |
| files::disk::work::tests::reset_after_panic_on_written_forgets_the_queue_and_keeps_the_edits | scenarios::disk_review::panic_of_the_disk_during_the_write_then_save_again, scenarios::disk::section_8_survives_a_panic_of_the_disk |
| files::disk::work::tests::reset_after_panic_releases_the_held_text_and_keeps_the_question | scenarios::panics::disk_questions_outlive_the_reset_of_disk_and_of_popup, scenarios::status::file_changed_outside_is_not_overwritten_and_told |
| files::disk::work::tests::saving_results_name_the_first_failure_and_count_the_rest | scenarios::status::refused_save_is_told_until_a_save_succeeds, scenarios::status::file_changed_outside_is_not_overwritten_and_told, scenarios::disk::sign_outside_the_encoding_asks_and_utf8_saves_it |
| files::file_moves::tests::cut_and_copied_rows_paste_into_the_chosen_folder | scenarios::files::cut_and_copied_are_pasted_into_the_chosen_folder, scenarios::files::third_paste_goes_beside_the_second |
| files::file_moves::tests::dragged_file_lands_in_the_folder_under_the_pointer_and_its_tab_follows | scenarios::files::carried_rows_land_in_the_folder_under_the_pointer, replay/дерево-протяжка.txt |
| files::file_moves::tests::folder_is_not_dropped_into_itself_and_esc_cancels | scenarios::file_moves::folder_is_not_dropped_into_itself_or_its_inner_folder |
| files::file_moves::tests::moved_folder_takes_its_tabs_open_folders_and_found_lines_along | scenarios::file_moves::found_lines_lead_to_the_new_path_of_a_renamed_folder, scenarios::file_moves::found_lines_move_with_the_renamed_folder_at_once, scenarios::files::renamed_folder_takes_its_tabs_and_open_folders_along |
| files::file_moves::tests::row_menu_keeps_the_marked_rows_and_offers_paste_after_a_copy | scenarios::files::row_menu_keeps_the_marked_and_offers_paste_after_a_copy, replay/дерево-панель.txt |
| files::file_ops::naming::tests::new_name_field_stands_in_the_tree_and_shows_refusals_under_itself | scenarios::files::name_field_makes_files_and_folders_and_shows_refusals, scenarios::files::name_field_rolls_with_the_tree, scenarios::files::refused_trash_leaves_everything, replay/дерево-имя.txt |
| files::file_ops::naming::tests::rename_field_takes_the_row_with_the_name_stem_selected | scenarios::file_moves::rename_field_selects_the_stem_before_the_last_dot, scenarios::files::renamed_open_file_keeps_its_tab_and_edits |
| files::file_ops::tests::gone_directory_closes_only_clean_tabs | scenarios::files::trash_asks_and_takes_the_clean_tabs_away, scenarios::files::edits_typed_while_the_file_goes_to_the_trash_stay |
| files::file_ops::tests::made_file_opens_and_takes_the_keys_from_the_tree | scenarios::files::plus_button_makes_a_file_in_the_root, scenarios::files::name_field_makes_files_and_folders_and_shows_refusals |
| files::file_ops::tests::moved_directory_takes_its_tabs_along | scenarios::files::renamed_folder_takes_its_tabs_and_open_folders_along, scenarios::files::renamed_open_file_keeps_its_tab_and_edits |
| files::file_ops::tests::reset_after_panic_on_done_ends_the_move_and_closes_the_name | scenarios::files::fall_on_the_result_of_a_rename_loses_nothing, scenarios::status::activity_of_a_fallen_owner_is_gone |
| files::file_ops::tests::trash_over_unsaved_edits_is_refused_without_a_question | scenarios::files::unsaved_edits_are_never_thrown_away |
| files::file_undo::tests::undone_copy_goes_to_the_trash_unless_changed_and_redo_brings_it_back | scenarios::file_moves::redo_brings_the_undone_copy_back, scenarios::files::undo_of_a_copy_spares_the_changed_one |
| files::file_undo::tests::undone_creation_removes_the_new_folders_too | scenarios::file_moves::undone_creation_removes_the_new_folders_too |
| files::file_undo::tests::undone_delete_returns_the_file_and_redo_deletes_it_again | scenarios::files::trash_asks_and_takes_the_clean_tabs_away, scenarios::files::undo_lost_with_its_thread_can_be_done_again |
| files::file_undo::tests::undone_move_brings_the_file_and_its_tab_back_and_redo_moves_again | scenarios::files::undo_goes_back_and_forth_and_waits_for_itself |
| files::state::tests::lost_read_fails_into_the_status_and_ends_its_work | scenarios::files::lost_reading_is_told_and_its_sign_goes_out |
| files::state::tests::reset_after_panic_drops_reads_and_their_work | scenarios::files::fallen_tree_keeps_its_rows_and_drops_what_it_carried, scenarios::status::activity_of_a_fallen_owner_is_gone |
| search::files::tests::any_listing_close_gives_the_keys_to_the_editor | scenarios::files::list_of_another_owner_takes_the_place_of_the_tree, scenarios::talk::saved_chats_are_listed_and_opened |
| search::files::tests::foreign_path_with_line_opens_the_project_file_there | scenarios::search::file_is_found_by_its_name_and_opened_at_the_place |
| search::files::tests::path_with_line_and_column_jumps_there_and_past_the_end_stops_at_the_edge | scenarios::found::place_in_the_open_file_is_in_the_history_and_stops_at_the_edge |
| search::files::tests::path_with_line_opens_a_closed_file_on_that_line | scenarios::search::file_is_found_by_its_name_and_opened_at_the_place |
| search::files::tests::shift_click_in_quick_open_opens_aside_and_closes_the_window | scenarios::found::shift_press_in_the_file_list_opens_aside_and_closes_the_line |
| search::finder::tests::alt_enter_puts_a_caret_on_every_match_and_closes_the_search | scenarios::search::alt_enter_puts_a_caret_on_every_match_and_closes_the_line |
| search::finder::tests::quick_open_opens_the_picked_file_and_its_shortcut_closes_it | scenarios::search::answers_about_files_come_only_to_the_open_line, scenarios::search::file_is_found_by_its_name_and_opened_at_the_place |
| search::finder::tests::regex_switch_with_a_bad_pattern_stops_the_search | scenarios::found::regex_switched_off_drops_the_error_and_finds_the_text_as_is, scenarios::search::switches_are_one_for_all_searches_and_a_bad_pattern_is_told |
| search::finder::tests::replace_all_in_a_file_is_one_undo_step_and_uses_groups | scenarios::search::replace_all_is_one_undo_step_and_says_how_many |
| search::finder::tests::replace_one_swaps_only_the_selected_match | scenarios::search::replace_swaps_the_selected_and_goes_to_the_next |
| search::finder::tests::reset_after_panic_search_on_open_asks_nothing_and_the_next_opens | scenarios::search::fallen_search_closes_its_line_and_opens_again |
| search::finder::tests::search_in_file_returns_back_to_where_it_started | scenarios::history::search_leaves_the_place_it_began_at, scenarios::search::typed_selects_the_nearest_and_steps_go_in_a_circle |
| search::project_search::replace::tests::closed_file_not_in_utf8_is_written_in_its_encoding_or_left_alone | scenarios::found::closed_file_not_in_utf8_is_written_in_its_encoding_or_left_alone |
| search::project_search::replace::tests::project_replace_edits_open_tabs_with_undo_and_writes_closed_files | scenarios::search::project_replace_edits_open_texts_and_writes_closed_files |
| search::project_search::replace::tests::tab_changed_while_replacing_is_left_alone_and_reported | scenarios::search::files_changed_meanwhile_are_not_overwritten |
| search::project_search::tests::found_lines_take_colors_of_a_clean_tab_at_once_and_of_the_file_on_disk_otherwise | scenarios::found::found_line_of_a_clean_tab_is_coloured_at_once_and_of_an_edited_one_from_the_disk, scenarios::search::found_lines_take_the_colours_of_their_files |
| search::project_search::tests::fresh_answer_to_the_same_search_replaces_the_list_and_keeps_the_pick | scenarios::search::window_opens_with_the_former_list_until_the_disk_changes |
| search::project_search::tests::status_tells_what_the_search_found | scenarios::found::cut_list_is_told_with_a_plus_and_the_search_in_progress_too |
| search::prompt::keys::tests::find_prompt_keys_submit_and_close | scenarios::search::typed_selects_the_nearest_and_steps_go_in_a_circle, scenarios::search::alt_enter_puts_a_caret_on_every_match_and_closes_the_line, replay/поиск-в-тексте.txt |
| search::prompt::tests::alt_letters_flip_switches_and_ctrl_r_toggles_the_replace_row | scenarios::search::switches_are_one_for_all_searches_and_a_bad_pattern_is_told, scenarios::search::selected_word_is_searched_and_the_former_text_stays_without_it, world::scenarios::keys_act_in_any_layout_and_type_only_plain_text |
| search::prompt::tests::reset_after_panic_prompt_on_ask_forgets_the_question_and_the_next_opens | scenarios::search::fallen_search_closes_its_line_and_opens_again |
| search::prompt::tests::undo_in_the_prompt_leaves_the_tab_alone | scenarios::found::undo_in_the_search_line_leaves_the_edited_tab_alone |
| search::state::tests::project_switch_forgets_search_and_files | scenarios::found::project_switch_drops_the_search_and_the_late_files_of_the_former_project |
| session::places::tests::places_of_closed_files_are_limited_and_the_session_ones_are_older | scenarios::kept::places_of_closed_files_are_limited_and_those_of_the_session_go_first |
| session::places::tests::reopened_file_comes_back_to_its_place_clamped_to_a_shortened_file | scenarios::kept::reopened_file_comes_back_to_its_place_clamped_to_a_shortened_file, scenarios::session::place_of_a_closed_file_comes_back_when_it_is_opened |
| session::places::tests::session_keeps_carets_scroll_and_folds_and_the_tab_gets_them_back | scenarios::kept::session_keeps_carets_scroll_and_folds_and_the_tab_gets_them_back |
| session::rescue::tests::panic_rescues_dirty_tabs_and_restore_brings_the_text_back | scenarios::session::rescued_text_is_asked_about_and_restored, scenarios::session::rescued_text_restored_into_an_open_text_replaces_it, scenarios::rules::edits_are_rescued_after_every_panic, scenarios::status::failure_leads_to_the_journal |
| session::state::tests::hidden_panel_is_kept_in_the_session_and_comes_back | scenarios::session::hidden_panel_share_and_encoding_are_written, scenarios::session::session_written_by_main_is_read |
| session::state::tests::idle_window_sets_no_write_deadline | scenarios::session::idle_window_writes_nothing, scenarios::session::session_is_written_on_its_deadline_after_an_action |
| session::state::tests::reset_after_panic_on_read_keeps_the_previous_session_file | scenarios::session::panic_while_the_session_is_handed_out_keeps_its_tabs, scenarios::session::session_is_not_written_over_before_it_is_read |
| session::state::tests::session_keeps_encodings_of_tabs_not_in_utf8 | scenarios::session::hidden_panel_share_and_encoding_are_written, scenarios::session::session_written_by_main_is_read |
| session::state::tests::toggled_wrap_is_kept_in_the_session_and_comes_back_with_it | scenarios::kept::wrap_off_of_the_session_beats_the_setting_and_is_written_back, scenarios::session::written_session_is_read_back_the_same |
| session::tests::chosen_folder_opens_through_the_project_switch | scenarios::session::chosen_folder_opens_here_without_a_project_and_in_a_new_window_with_one, scenarios::session::project_does_not_change_without_the_answer_about_the_edits |
| session::tests::current_project_stays_and_last_row_passes_the_pick_up | scenarios::kept::last_row_passes_the_pick_up_and_the_open_project_stays |
| session::tests::forgotten_project_leaves_the_recent_file | scenarios::session::welcome_keys_pick_open_and_forget |
| session::tests::project_switch_keeps_the_width_of_the_shown_panel | scenarios::kept::project_switch_keeps_the_width_of_the_files_panel |
| session::tests::recent_project_is_forgotten_the_same_way_by_every_path | scenarios::kept::recent_project_is_forgotten_by_the_cross_of_its_row, scenarios::kept::delete_in_the_row_menu_of_the_welcome_forgets_the_project, scenarios::session::welcome_keys_pick_open_and_forget, scenarios::session::welcome_rows_are_pressed_and_forgotten_by_the_pointer |
| lang::diag::checks::tests::each_edited_file_keeps_its_own_due_time | scenarios::language::each_edited_file_is_checked_after_its_own_pause |
| lang::diag::checks::tests::whole_check_forgets_files_out_of_scope | не нужен: внутренняя таблица поколений итогов своих проверок старого (seen), видимого итога тест не проверяет |
| lang::diag::fixes::tests::alt_enter_asks_the_server_and_several_fixes_are_a_list_to_choose | scenarios::diag::alt_enter_asks_the_server_with_its_problems_and_the_chosen_fix_edits_the_text, scenarios::diag::nothing_to_fix_is_told_at_the_caret |
| lang::diag::fixes::tests::chosen_fix_adds_its_lines_in_the_server_order | scenarios::diag::edits_of_one_place_go_in_the_order_of_the_server, scenarios::diag::fix_of_the_former_text_is_dropped |
| lang::diag::fixes::tests::question_carries_the_server_problems_under_the_cursor | scenarios::language::fixes_are_asked_only_with_the_problems_the_cursor_is_in |
| lang::diag::fixes::tests::single_fix_is_a_list_too_and_enter_keeps_the_cursor_on_its_text | scenarios::diag::alt_enter_asks_the_server_with_its_problems_and_the_chosen_fix_edits_the_text, replay/замечания.txt |
| lang::diag::problems::tests::flagged_files_follow_merged_problems_by_the_worst_level | scenarios::diag::own_problems_of_a_closed_file_stay_in_the_tree_and_the_server_ones_go, scenarios::diag::error_mark_is_over_the_warning_mark_next_to_it, scenarios::diag::problems_of_the_server_are_underlined_marked_and_flag_the_name |
| lang::diag::problems::tests::underlines_below_an_inserted_line_follow_their_text | scenarios::diag::problems_follow_the_edits |
| lang::diag::tests::reset_after_panic_on_edited_keeps_the_problems_and_copies_agree | scenarios::diag::reset_keeps_the_problems_and_the_queue, scenarios::panics::every_owner_survives_a_panic_in_on |
| lang::hints::completion::tests::caret_after_inserted_lines | scenarios::language::caret_stands_after_the_inserted_lines |
| lang::hints::completion::tests::closed_completion_leaves_buttons_toggling | scenarios::pointer::button_never_closes_what_another_opened, scenarios::focus::menu_closes_by_its_own_button_and_by_a_press_outside |
| lang::hints::completion::tests::every_way_of_closing_completion_cancels_the_question | scenarios::language::every_way_of_closing_the_list_withdraws_its_question, scenarios::completion::other_key_closes_the_list_and_goes_on |
| lang::hints::completion::tests::folded_list_keeps_the_question_and_the_answer_opens_it | scenarios::completion::folded_list_keeps_the_question_and_the_answer_opens_it |
| lang::hints::docs::tests::doc_shot | не нужен: снимок докблоков в PNG по переменным окружения для глаз, без проверок |
| lang::hints::docs::tests::jump_or_edit_inside_opens_the_block_and_it_stays_open | scenarios::language::jump_or_edit_inside_a_docblock_opens_it_and_it_stays_open |
| lang::hints::docs::tests::library_docblocks_are_rendered_and_toggled_by_click_and_menu | scenarios::hints::library_docblocks_are_rendered_and_toggled_by_click_and_menu, scenarios::hints::docblock_height_follows_the_width_and_the_code_size, scenarios::language::sign_of_a_docblock_shown_as_text_renders_only_it_again |
| lang::hints::docs::tests::link_in_a_block_opens_the_page_or_asks_where_the_name_is_defined | scenarios::language::links_of_a_docblock_open_the_page_or_ask_where_the_name_is_defined |
| lang::hints::docs::tests::project_files_keep_their_docblocks_as_text | scenarios::hints::project_files_keep_their_docblocks_as_text |
| lang::hints::inlays::tests::inlays_follow_edits_until_the_answer_and_go_with_the_setting | scenarios::hints::inlays_follow_edits_until_the_answer_and_go_with_the_setting, scenarios::hints::inlays_of_the_former_text_are_not_shown, scenarios::language::inlays_take_characters_and_label_parts_and_go_with_their_sign |
| lang::hints::known::tests::arrived_inlays_replace_only_their_lines_and_stay_sorted | scenarios::language::arrived_inlays_replace_only_their_lines_and_stay_sorted |
| lang::hints::signature::tests::typed_call_sign_asks_and_only_the_answer_about_the_current_place_shows | scenarios::hints::signature_comes_by_the_call_sign_and_turns_its_overloads, scenarios::hints::signature_by_ctrl_p_and_its_answer_only_for_the_place_asked |
| lang::hints::tests::reset_after_panic_on_caret_drops_the_hints_and_copies_agree | scenarios::hints::fresh_answer_after_a_fall_is_asked_again, scenarios::panics::every_owner_survives_a_panic_in_on |
| lang::nav::code_nav::hierarchy::tests::changed_parent_file_on_disk_is_asked_again | scenarios::language::changed_parent_file_on_disk_is_asked_again |
| lang::nav::code_nav::hierarchy::tests::click_on_a_sign_goes_to_the_only_method_and_on_several_lists_them | scenarios::language::press_on_a_sign_goes_to_the_only_method_and_lists_several |
| lang::nav::code_nav::hierarchy::tests::heirs_in_libraries_and_in_the_same_file_are_left_out | scenarios::language::heirs_in_libraries_and_in_the_same_file_are_left_out |
| lang::nav::code_nav::hierarchy::tests::interface_only_sign_stays_green | scenarios::language::interface_only_sign_is_up_but_not_inherited |
| lang::nav::code_nav::hierarchy::tests::method_signs_below_an_inserted_line_follow_their_text | scenarios::nav::method_signs_come_from_the_hierarchy_and_follow_edits, scenarios::nav::sign_leads_to_the_parent_method_moved_by_edits, replay/переход-иерархия.txt |
| lang::nav::code_nav::hierarchy::tests::server_without_type_hierarchy_is_not_asked_and_gives_no_signs | scenarios::language::server_without_type_hierarchy_is_not_asked_and_gives_no_signs |
| lang::nav::code_nav::hierarchy::tests::signs_come_from_the_type_hierarchy_of_the_server | scenarios::language::signs_come_from_the_type_hierarchy_of_the_server |
| lang::nav::code_nav::links::tests::link_under_cursor_is_found_for_ctrl_b_and_ctrl_click | scenarios::nav::address_in_the_text_is_a_link_at_once_and_ctrl_b_opens_it |
| lang::nav::code_nav::tests::found_namespace_dir_is_shown_in_tree | scenarios::language::found_namespace_dir_opens_the_panel_and_its_row_is_seen_chosen |
| lang::nav::code_nav::tests::missing_namespace_dir_leaves_tree_and_tells_at_cursor | scenarios::nav::php_namespace_is_shown_in_the_tree_or_told_missing, scenarios::nav::nothing_found_is_told_at_the_cursor_until_a_key_or_its_time |
| lang::nav::code_nav::tests::tip_goes_out_on_pointer_move_beyond_jitter | scenarios::language::tip_at_the_cursor_stays_while_the_pointer_only_jitters |
| lang::nav::tests::reset_after_panic_on_edited_keeps_the_marks_and_copies_agree | scenarios::panics::every_owner_survives_a_panic_in_on |
| lang::parse::tests::reset_after_panic_on_edited_highlights_again_and_copies_agree | scenarios::colors::fallen_owner_keeps_the_colours_and_parses_again, scenarios::panics::every_owner_survives_a_panic_in_on |
| lang::parse::text_analysis::tests::colors_below_an_edit_that_moves_lines_follow_their_text | scenarios::colors::colours_and_folds_follow_the_edit_until_the_fresh_answer, scenarios::servers::text_sent_by_the_question_is_coloured_after_the_pause |
| lang::parse::text_analysis::tests::forgotten_syntax_leaves_no_signs_and_no_colors | scenarios::colors::language_switched_off_takes_the_colours_away |
| lang::parse::text_analysis::tests::line_marks_below_an_inserted_line_follow_their_text | scenarios::language::interface_signs_below_an_inserted_line_follow_their_text |
| lang::parse::text_analysis::tests::tokens_of_an_older_text_stay_while_the_line_count_holds | scenarios::servers::text_sent_by_the_question_is_coloured_after_the_pause |
| lang::syntax::pieces::tests::cut_keeps_the_part_of_spans_inside_the_piece_from_its_place_in_the_text | scenarios::pieces::piece_takes_the_colours_of_its_place_in_the_line |
| lang::syntax::pieces::tests::file_on_disk_is_parsed_once_until_it_changes | scenarios::colors::pieces_of_a_file_on_disk_are_parsed_once_until_it_changes |
| lang::syntax::pieces::tests::php_line_without_its_own_tag_is_colored_as_php | scenarios::pieces::php_line_without_its_own_tag_is_coloured_as_php |
| lang::syntax::pieces::tests::piece_inside_a_block_comment_is_a_comment | scenarios::pieces::piece_inside_a_block_comment_is_a_comment |
| lang::syntax::pieces::tests::piece_inside_a_multiline_string_of_another_language_is_a_string | scenarios::pieces::piece_inside_a_multiline_string_is_a_string |
| lsp::cached::tests::change_on_disk_drops_the_answers_about_the_project | scenarios::hover::answers_outlive_our_writes_and_a_foreign_change_takes_only_its_own, scenarios::hover::change_on_disk_outdates_the_answer_and_own_save_does_not |
| lsp::cached::tests::questions_while_typing_are_not_cached_and_file_questions_know_their_file | scenarios::servers::answers_given_while_typing_are_not_saved, scenarios::hover::answers_outlive_our_writes_and_a_foreign_change_takes_only_its_own |
| lsp::cached::tests::usages_asked_again_come_at_once_from_the_cache_and_fresh_ones_keep_the_pick | scenarios::nav::fresh_answer_replaces_the_rows_of_the_open_list, scenarios::servers::saved_answer_comes_at_once_and_the_fresh_one_only_when_it_differs, scenarios::hover::change_on_disk_outdates_the_answer_and_own_save_does_not |
| lsp::language_servers::lifecycle::tests::failed_preparation_waits_for_ctrl_b | scenarios::servers::command_not_found_waits_for_the_request |
| lsp::language_servers::lifecycle::tests::reset_after_panic_servers | scenarios::panics::servers_reset_stops_the_process_and_opens_the_texts_anew, scenarios::panics::question_to_the_fallen_servers_is_refused_and_the_process_is_one, scenarios::panics::every_owner_survives_a_panic_in_handle |
| lsp::language_servers::lifecycle::tests::server_refusing_to_start_waits_for_ctrl_b | scenarios::servers::server_that_did_not_start_tells_why_and_waits_for_the_request, scenarios::servers::fallen_server_is_raised_by_the_request_and_by_another_project |
| lsp::language_servers::lifecycle::tests::server_that_stops_at_once_waits_for_ctrl_b | world::scenarios::server_dead_at_once_is_not_raised_again, scenarios::servers::fallen_server_is_raised_by_the_request_and_by_another_project |
| lsp::language_servers::tests::edit_reaches_the_server_after_the_typing_pause | scenarios::races::three_signs_go_to_the_server_at_once_after_the_pause |
| lsp::language_servers::tests::language_row_tells_what_its_server_is_doing | scenarios::language::language_row_tells_what_its_server_is_doing |
| vcs::handle::tests::branches_arriving_later_select_the_first_branch_not_the_title | replay/git-ветки.txt |
| vcs::handle::tests::reset_after_panic_vcs_on_the_heads_closes_its_branch_line_and_copies_agree | scenarios::language::fall_on_the_arriving_branches_closes_the_branch_line |
| vcs::handle::tests::typed_letters_are_marked_in_branch_names | replay/git-ветки.txt |
| vcs::lines::tests::changed_lines_and_authors_below_an_inserted_line_follow_their_text | scenarios::language::changed_lines_and_authors_below_an_inserted_line_follow_their_text |
| viewers::preview_selection::tests::double_press_selects_a_word_and_triple_the_paragraph | scenarios::preview::drag_selects_and_ctrl_c_copies_the_shown_text |
| viewers::preview_selection::tests::drag_across_blocks_selects_and_ctrl_c_copies_the_visible_text | scenarios::preview::drag_selects_and_ctrl_c_copies_the_shown_text, scenarios::preview::ctrl_c_copies_what_has_the_keys, replay/предпросмотр-выделение.txt |
| viewers::preview_selection::tests::press_on_a_link_keeps_it_only_without_a_drag | scenarios::preview::press_on_a_link_opens_it_only_without_a_drag |
| viewers::tests::kind_of_file_by_name | scenarios::kinds::kind_of_the_tab_comes_from_the_name_of_the_file |
| viewers::tests::picture_changed_without_a_watch_event_is_read_again_on_focus | scenarios::viewers::changed_picture_is_read_again_by_the_watch_and_on_focus |
| viewers::tests::player_under_a_menu_is_not_started | scenarios::kinds::player_under_a_menu_is_not_started |
| viewers::tests::reset_after_panic_forgets_the_views_and_reads_them_again | scenarios::viewers::reset_reads_the_views_again, scenarios::panics::every_owner_survives_a_panic_in_handle |
| viewers::tests::shown_markdown_is_parsed_by_its_own_thread_and_a_late_parse_is_dropped | scenarios::preview::parse_of_a_closed_text_is_dropped, scenarios::preview::markdown_stands_right_of_the_text_and_toggles, scenarios::kinds::hidden_preview_parses_nothing_and_shown_again_parses_the_text_once |
| viewers::tests::video_tab_waits_for_its_frame_and_keeps_the_failure | scenarios::viewers::video_frame_comes_from_ffmpeg_with_its_info, scenarios::kinds::video_tab_keeps_the_failure_of_a_lost_frame, scenarios::kinds::binary_file_without_its_own_view_tells_its_format_and_size |
