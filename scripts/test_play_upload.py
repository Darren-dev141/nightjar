#!/usr/bin/env python3
"""Tests for play_upload.py's release notes, store listings, track release and review guards."""

import io
import json
import sys
import tempfile
import unittest
from contextlib import redirect_stderr, redirect_stdout
from pathlib import Path
from types import SimpleNamespace

sys.path.insert(0, str(Path(__file__).resolve().parent))
import play_upload  # noqa: E402


class FakeHttpError(Exception):
    def __init__(self, status, content, message='http error'):
        super().__init__(message)
        self.resp = SimpleNamespace(status=status)
        self.content = content


class FakeRequest:
    def __init__(self, result=None, error=None):
        self._result = result
        self._error = error

    def execute(self):
        if self._error is not None:
            raise self._error
        return self._result


class FakeEdits:
    def __init__(self, *, commit_error=None, bundles=None):
        self.commit_calls = []
        self.delete_calls = []
        self._commit_error = commit_error
        self._bundles = bundles or []

    def commit(self, **kwargs):
        self.commit_calls.append(kwargs)
        return FakeRequest(result={'id': kwargs['editId']}, error=self._commit_error)

    def delete(self, **kwargs):
        self.delete_calls.append(kwargs)
        return FakeRequest(result={})

    def bundles(self):
        parent = self

        class Bundles:
            def list(self, **kwargs):
                return FakeRequest(result={'bundles': parent._bundles})

        return Bundles()


class FakePublisher:
    """Play with review states per track and the tracks an edit shows."""

    def __init__(self, states, tracks):
        self.states = states
        self.track_bodies = tracks
        self.updates = []
        self.edit = FakeEdits()
        self.edit.insert = lambda **kwargs: FakeRequest(result={'id': 'edit'})
        self.edit.tracks = lambda: SimpleNamespace(
            get=lambda **kwargs: FakeRequest(result=self.track_bodies[kwargs['track']]),
            update=lambda **kwargs: self.updates.append(kwargs) or FakeRequest(result={}))

    def edits(self):
        return self.edit

    def applications(self):
        def releases(parent):
            return FakeRequest(result={'releases': [
                {'releaseName': name, 'activeArtifacts': [{'versionCode': code}],
                 'releaseLifecycleState': play_upload.STATE_PREFIX + state}
                for name, code, state in self.states[parent.rsplit('/', 1)[1]]
            ]})
        return SimpleNamespace(tracks=lambda: SimpleNamespace(
            releases=lambda: SimpleNamespace(list=releases)))


class PromotionTest(unittest.TestCase):
    NOTES = [{'language': 'en-US', 'text': 'x'}]

    def publisher(self, beta_state='PUBLISHED', beta_status='completed', live=447):
        return FakePublisher(
            {'beta': [('8.0.2', 457, beta_state)],
             'production': [('7.9.0', live, 'PUBLISHED'), ('8.0.0', 455, 'IN_REVIEW')]},
            {'beta': {'releases': [{'name': '8.0.2', 'versionCodes': ['457'], 'status': beta_status,
                                    'releaseNotes': self.NOTES}]},
             'production': {'releases': [{'name': '8.0.0', 'versionCodes': ['455'], 'status': 'completed'}]}})

    def run_quietly(self, action, *args, **kwargs):
        with redirect_stdout(io.StringIO()):
            action(*args, **kwargs)

    def test_promotes_the_approved_beta_bundle_and_nothing_else(self):
        publisher = self.publisher()
        self.run_quietly(play_upload.promote, publisher, '8.0.2')
        (update,) = publisher.updates
        self.assertEqual(update['track'], 'production')
        self.assertEqual(update['body']['releases'], [
            {'name': '8.0.2', 'versionCodes': ['457'], 'status': 'completed', 'releaseNotes': self.NOTES}])
        self.assertEqual(publisher.edit.commit_calls[0]['changesInReviewBehavior'], 'ERROR_IF_IN_REVIEW')

    def test_refuses_a_beta_google_has_not_published(self):
        for state in ('IN_REVIEW', 'NOT_APPROVED', 'APPROVED_NOT_PUBLISHED', 'DRAFT', 'UNSPECIFIED'):
            with self.subTest(state=state):
                publisher = self.publisher(beta_state=state)
                with self.assertRaisesRegex(SystemExit, state):
                    play_upload.promote(publisher, '8.0.2')
                self.assertEqual((publisher.updates, publisher.edit.commit_calls), ([], []))

    def test_refuses_a_halted_beta(self):
        publisher = self.publisher(beta_status='halted')
        with self.assertRaisesRegex(SystemExit, 'halted'):
            play_upload.promote(publisher, '8.0.2')
        self.assertEqual((publisher.updates, publisher.edit.commit_calls), ([], []))
        self.assertEqual(len(publisher.edit.delete_calls), 1)

    def test_refuses_another_version_or_one_production_already_passed(self):
        with self.assertRaisesRegex(SystemExit, 'not on the beta track'):
            play_upload.promote(self.publisher(), '8.0.0')
        with self.assertRaisesRegex(SystemExit, 'not newer'):
            play_upload.promote(self.publisher(live=457), '8.0.2')

    def withdraw(self, publisher):
        with tempfile.TemporaryDirectory() as metadata:
            changelog = Path(metadata, 'en-US', 'changelogs', '447.txt')
            changelog.parent.mkdir(parents=True)
            changelog.write_text('x', encoding='utf-8')
            self.run_quietly(play_upload.withdraw_production, publisher, metadata)

    def test_withdraw_never_restarts_a_halted_release(self):
        two_public = self.publisher()
        two_public.states['production'][1] = ('8.0.0', 455, 'PUBLISHED')
        halted = self.publisher()
        halted.track_bodies['production']['releases'].append({'versionCodes': ['447'], 'status': 'halted'})
        for publisher in (two_public, halted):
            with self.assertRaisesRegex(SystemExit, 'Play Console'):
                self.withdraw(publisher)
            self.assertEqual((publisher.updates, publisher.edit.commit_calls), ([], []))

    def test_cancelling_a_review_must_not_resubmit_production(self):
        publisher = self.publisher()
        with self.assertRaisesRegex(SystemExit, '8.0.0'):
            play_upload.refuse_resubmitting_production(publisher)
        publisher.states['production'].pop()
        play_upload.refuse_resubmitting_production(publisher)

    def test_withdraw_puts_production_back_to_the_public_release(self):
        publisher = self.publisher()
        self.withdraw(publisher)
        (update,) = publisher.updates
        self.assertEqual(update['body'], {'track': 'production', 'releases': [
            {'name': '7.9.0', 'versionCodes': ['447'], 'status': 'completed', 'releaseNotes': self.NOTES}]})
        self.assertEqual(publisher.edit.commit_calls[0]['changesInReviewBehavior'], 'CANCEL_IN_REVIEW_AND_SUBMIT')

    def test_withdraw_changes_nothing_when_the_newest_release_is_public(self):
        publisher = self.publisher(live=455)
        publisher.states['production'].pop()
        self.withdraw(publisher)
        self.assertEqual((publisher.updates, publisher.edit.commit_calls), ([], []))

    def test_withdraw_needs_a_public_release(self):
        publisher = self.publisher()
        publisher.states['production'] = [('8.0.0', 455, 'IN_REVIEW')]
        with self.assertRaises(SystemExit):
            self.withdraw(publisher)
        self.assertEqual(publisher.updates, [])

    def test_production_takes_no_upload_and_actions_exclude_each_other(self):
        upload = ['--bundle', 'a.aab', '--metadata', 'm', '--name', '8.0.2']
        self.assertEqual(play_upload.parse_args(upload).track, 'beta')
        for argv in ([*upload, '--track', 'production'], ['--promote', '8.0.2', '--withdraw-production']):
            with self.subTest(argv=argv), redirect_stderr(io.StringIO()), self.assertRaises(SystemExit):
                play_upload.parse_args(argv)


class ReleaseNotesTest(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.root = Path(self.tmp.name)

    def tearDown(self):
        self.tmp.cleanup()

    def changelog(self, locale, code, text):
        path = self.root / locale / 'changelogs' / f'{code}.txt'
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text, encoding='utf-8')

    def write(self, rel, text='x'):
        path = self.root / rel
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text, encoding='utf-8')
        return path

    def test_maps_locales_and_trims(self):
        self.changelog('en-US', 386, '• Fixed things.\n')
        self.changelog('de', 386, '• Dinge repariert.\n')
        self.changelog('de', 385, 'old')
        self.assertEqual(play_upload.release_notes(self.root, 386), [
            {'language': 'de-DE', 'text': '• Dinge repariert.'},
            {'language': 'en-US', 'text': '• Fixed things.'},
        ])

    def test_missing_changelog_gives_no_notes(self):
        self.changelog('en-US', 385, 'x')
        self.assertEqual(play_upload.release_notes(self.root, 386), [])

    def test_rejects_notes_over_limit(self):
        self.changelog('en-US', 386, 'x' * (play_upload.NOTES_LIMIT + 1))
        with self.assertRaises(ValueError):
            play_upload.release_notes(self.root, 386)

    def test_repository_changelogs_fit(self):
        metadata = Path(__file__).resolve().parent.parent / 'fastlane' / 'metadata' / 'android'
        for changelog in metadata.glob('*/changelogs/*.txt'):
            with self.subTest(changelog=changelog):
                self.assertLessEqual(len(changelog.read_text(encoding='utf-8').strip()), play_upload.NOTES_LIMIT)

    def test_store_listings_maps_locales_and_checks_limits(self):
        self.write('en-US/title.txt', 'Nightjar\n')
        self.write('en-US/short_description.txt', 'Short text\n')
        self.write('en-US/full_description.txt', 'Full text\n')
        self.write('de/title.txt', 'Nightjar\n')
        self.write('de/full_description.txt', 'Volltext\n')
        self.assertEqual(play_upload.store_listings(self.root), [
            {'language': 'de-DE', 'title': 'Nightjar', 'fullDescription': 'Volltext'},
            {'language': 'en-US', 'title': 'Nightjar', 'shortDescription': 'Short text', 'fullDescription': 'Full text'},
        ])

    def test_rejects_description_over_limit(self):
        self.write('en-US/full_description.txt', 'x' * (play_upload.FULL_DESC_LIMIT + 1))
        with self.assertRaises(ValueError):
            play_upload.store_listings(self.root)

    def test_store_images_collects_graphics_and_sorted_screenshots(self):
        self.write('en-US/images/featureGraphic.png')
        self.write('en-US/images/tvBanner.png')
        self.write('en-US/images/phoneScreenshots/2_second.png')
        self.write('en-US/images/phoneScreenshots/1_first.png')
        self.write('en-US/images/phoneScreenshots/notes.txt')
        self.assertEqual(
            [(lang, kind, [p.name for p in paths]) for lang, kind, paths in play_upload.store_images(self.root)],
            [
                ('en-US', 'featureGraphic', ['featureGraphic.png']),
                ('en-US', 'tvBanner', ['tvBanner.png']),
                ('en-US', 'phoneScreenshots', ['1_first.png', '2_second.png']),
            ],
        )

    def test_ten_inch_screenshots_fall_back_to_seven_inch_unless_overridden(self):
        self.write('en-US/images/sevenInchScreenshots/1_home.png')
        self.write('en-US/images/sevenInchScreenshots/2_game.png')
        self.assertEqual(
            [(lang, kind, [p.name for p in paths]) for lang, kind, paths in play_upload.store_images(self.root)],
            [
                ('en-US', 'sevenInchScreenshots', ['1_home.png', '2_game.png']),
                ('en-US', 'tenInchScreenshots', ['1_home.png', '2_game.png']),
            ],
        )
        self.write('en-US/images/tenInchScreenshots/1_large.png')
        self.assertEqual(
            [(lang, kind, [p.name for p in paths]) for lang, kind, paths in play_upload.store_images(self.root)],
            [
                ('en-US', 'sevenInchScreenshots', ['1_home.png', '2_game.png']),
                ('en-US', 'tenInchScreenshots', ['1_large.png']),
            ],
        )

    def test_repository_store_listings_and_images_valid(self):
        metadata = Path(__file__).resolve().parent.parent / 'fastlane' / 'metadata' / 'android'
        listings = play_upload.store_listings(metadata)
        self.assertEqual({item['language'] for item in listings}, {'en-US', 'de-DE'})
        images = dict((kind, paths) for _, kind, paths in play_upload.store_images(metadata))
        self.assertIn('featureGraphic', images)
        self.assertIn('tvBanner', images)
        self.assertGreaterEqual(len(images['phoneScreenshots']), 2)
        self.assertGreaterEqual(len(images['sevenInchScreenshots']), 2)
        self.assertGreaterEqual(len(images['tenInchScreenshots']), 2)
        self.assertGreaterEqual(len(images['tvScreenshots']), 2)

    def test_track_release(self):
        self.assertEqual(play_upload.track_release(386, '4.12.9', 'completed', []),
                         {'name': '4.12.9', 'versionCodes': ['386'], 'status': 'completed'})
        notes = [{'language': 'en-US', 'text': 'x'}]
        self.assertEqual(play_upload.track_release(386, '4.12.9', 'draft', notes)['releaseNotes'], notes)

    def test_is_in_review_error_matches_play_precondition_responses(self):
        reason_payload = json.dumps({
            'error': {
                'code': 400,
                'message': 'You already have changes in review.',
                'status': 'FAILED_PRECONDITION',
                'details': [{'reason': 'CHANGES_ALREADY_IN_REVIEW'}],
            }
        }).encode('utf-8')
        self.assertTrue(play_upload.is_in_review_error(FakeHttpError(400, reason_payload)))

        message_only_payload = json.dumps({
            'error': {'code': 400, 'message': 'You already have changes in review. Wait for it to complete.'}
        }).encode('utf-8')
        self.assertTrue(play_upload.is_in_review_error(FakeHttpError(400, message_only_payload)))

        other_400 = FakeHttpError(400, json.dumps({'error': {'message': play_upload.DRAFT_APP_ERROR}}).encode('utf-8'))
        self.assertFalse(play_upload.is_in_review_error(other_400))

        wrong_status = FakeHttpError(500, reason_payload)
        self.assertFalse(play_upload.is_in_review_error(wrong_status))

    def test_commit_edit_defaults_to_error_if_in_review(self):
        edits = FakeEdits()
        committed = play_upload.commit_edit(edits, 'edit-1', label='7.5.1', error_types=(FakeHttpError,))
        self.assertTrue(committed)
        self.assertEqual(edits.commit_calls, [{
            'packageName': play_upload.PACKAGE,
            'editId': 'edit-1',
            'changesInReviewBehavior': 'ERROR_IF_IN_REVIEW',
        }])
        self.assertEqual(edits.delete_calls, [])

    def test_commit_edit_cancel_in_review_passes_cancel_behavior(self):
        edits = FakeEdits()
        committed = play_upload.commit_edit(
            edits, 'edit-2', cancel_in_review=True, label='7.5.1', error_types=(FakeHttpError,),
        )
        self.assertTrue(committed)
        self.assertEqual(edits.commit_calls[0]['changesInReviewBehavior'], 'CANCEL_IN_REVIEW_AND_SUBMIT')

    def test_commit_edit_skips_and_deletes_edit_when_in_review_and_skip_enabled(self):
        payload = json.dumps({
            'error': {
                'code': 400,
                'message': 'You already have changes in review.',
                'details': [{'reason': 'CHANGES_ALREADY_IN_REVIEW'}],
            }
        }).encode('utf-8')
        edits = FakeEdits(commit_error=FakeHttpError(400, payload))
        buf = io.StringIO()
        with redirect_stdout(buf):
            committed = play_upload.commit_edit(
                edits, 'edit-3', skip_if_in_review=True, label='7.5.1 (437)', error_types=(FakeHttpError,),
            )
        self.assertFalse(committed)
        self.assertEqual(edits.delete_calls, [{'packageName': play_upload.PACKAGE, 'editId': 'edit-3'}])
        self.assertIn('::warning::', buf.getvalue())
        self.assertIn('7.5.1 (437)', buf.getvalue())

    def test_commit_edit_exits_and_deletes_edit_when_in_review_without_skip(self):
        payload = json.dumps({
            'error': {
                'code': 400,
                'message': 'You already have changes in review.',
                'details': [{'reason': 'CHANGES_ALREADY_IN_REVIEW'}],
            }
        }).encode('utf-8')
        edits = FakeEdits(commit_error=FakeHttpError(400, payload))
        with self.assertRaises(SystemExit) as ctx:
            play_upload.commit_edit(edits, 'edit-4', label='7.5.1 (437)', error_types=(FakeHttpError,))
        self.assertEqual(edits.delete_calls, [{'packageName': play_upload.PACKAGE, 'editId': 'edit-4'}])
        self.assertIn('--cancel-in-review', str(ctx.exception))

    def test_commit_edit_reraises_unrelated_http_error(self):
        error = FakeHttpError(403, b'{"error":{"message":"Release in track targeting no countries"}}')
        edits = FakeEdits(commit_error=error)
        with self.assertRaises(FakeHttpError):
            play_upload.commit_edit(
                edits, 'edit-5', skip_if_in_review=True, label='7.5.1', error_types=(FakeHttpError,),
            )
        self.assertEqual(edits.delete_calls, [])

    def test_find_existing_bundle_version_code_matches_sha256(self):
        sample = self.write('sample.aab', 'bundle-bytes')
        digest = play_upload.file_sha256(sample)
        edits = FakeEdits(bundles=[
            {'versionCode': 435, 'sha256': '0' * 64},
            {'versionCode': 436, 'sha256': digest.upper()},
        ])
        self.assertEqual(play_upload.find_existing_bundle_version_code(edits, 'edit-6', digest), 436)
        self.assertIsNone(play_upload.find_existing_bundle_version_code(edits, 'edit-6', 'f' * 64))

    def test_parse_args_rejects_mutually_exclusive_in_review_flags(self):
        with redirect_stderr(io.StringIO()), self.assertRaises(SystemExit):
            play_upload.parse_args(['--sync-listing', '--metadata', str(self.root), '--cancel-in-review', '--skip-if-in-review'])


if __name__ == '__main__':
    unittest.main()
