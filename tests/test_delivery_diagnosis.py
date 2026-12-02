import unittest
from auto_monitor.delivery_diagnosis import diagnose


class DeliveryDiagnosisTests(unittest.TestCase):
    def setUp(self):
        self.w={'role':'worker','index':2,'tree':'tree','scope':'module','module_ids':['M'],'status':'done'}
        self.r={**self.w,'role':'reviewer','status':'continue'}

    def test_stale_or_different_scope_is_not_disagreement(self):
        for other in [{'index':1},{'tree':'older'},{'module_ids':['N']},{'scope':'requirement'}]:
            self.assertEqual(diagnose([self.w,{**self.r,**other}])['code'],'no_comparable_review')

    def test_comparable_claims_and_watcher_result_are_separate(self):
        self.assertEqual(diagnose([self.w,self.r])['code'],'worker_reviewer_disagree')
        self.assertEqual(diagnose([{**self.w,'status':'continue'},self.r])['code'],'both_incomplete')
        self.assertEqual(diagnose([self.w,{**self.r,'status':'done'}])['code'],'joint_claim_delivery_unconfirmed')
        check={'round':2,'tree':'tree','checks':[{'status':'check_failed','exit_code':1}]}
        self.assertEqual(diagnose([self.w,{**self.r,'status':'done'}],acceptance=check)['code'],'watcher_gate_rejected')
        self.assertEqual(diagnose([self.w,{**self.r,'status':'done'}],acceptance={**check,'round':1})['code'],
                         'joint_claim_delivery_unconfirmed')
